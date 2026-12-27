import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { signedPowerScale } from './axis';
import type { Lane } from './markTypes';
import type { Lines } from './option';
import { type Chart, Stack } from './Stack';
import { useSwitches } from './switches';
import { useZoom } from './useZoom';

// jsdom has no canvas. What a chart gets is all that is looked at here.
const { drawn } = vi.hoisted(() => ({ drawn: [] as Lines[] }));
vi.mock('./LineChart', async () => {
  const { memo } = await import('react');
  return {
    default: memo((lines: Lines) => {
      drawn.push(lines);
      return null;
    }),
  };
});
beforeAll(async () => {
  await import('./LineChart');
});

const CHART: Chart = {
  keys: [{ place: 'solar', name: '発電' }],
  unit: 'kW',
  height: 9,
  // Twenty minutes, and the same of another day in steps of ten.
  series: [
    { color: '--solar', values: Array(20).fill(1) },
    { color: '--solar', values: [4, 2], isPale: true, stepMinutes: 10 },
  ],
  scaleOf: () => ({ max: 4, interval: 1 }),
};
const LANE: Lane = { name: '異常', items: [{ from: 0, to: 1, look: 'high' }] };

beforeEach(() => {
  drawn.length = 0;
});

const TICKS: [] = [];

function Shown({ lanes, charts = [CHART] }: { lanes: readonly Lane[]; charts?: Chart[] }) {
  return (
    <Stack
      charts={charts}
      switches={useSwitches()}
      length={20}
      zoom={useZoom('day')}
      stepMinutes={1}
      ticks={TICKS}
      first={0}
      last={19}
      timeOf={String}
      rowsAt={() => []}
      longestSpan="00:00～00:00"
      spanText={() => ''}
      present={30}
      lanes={lanes}
    />
  );
}

async function show(lanes: readonly Lane[]) {
  await act(async () => {
    render(<Shown lanes={lanes} />);
  });
  fireEvent.keyDown(screen.getByRole('slider'), { key: 'End' });
}

it('has a dot on the line of another period where that has its value', async () => {
  await show([]);
  const dots = [...document.querySelectorAll<HTMLElement>('[class*=_dot_]')];
  expect(dots.map(({ dataset, style }) => [dataset.pale, style.top])).toEqual([
    [undefined, 'calc(75% - 1rem)'],
    // 2 of 4, which is that of the second ten minutes.
    ['true', 'calc(50% - 0.5rem)'],
  ]);
});

it('ends the line at the selected step above the rows with the marks', async () => {
  const cursor = () => document.querySelector<HTMLElement>('[class*=_cursor_]')?.style.bottom;
  await show([]);
  expect(cursor()).toBe('1.5rem');
  cleanup();
  await show([LANE, LANE]);
  expect(cursor()).toBe('4rem');
});

/** That of the two hours below. */
let zoom: ReturnType<typeof useZoom>;
function Long({ chart }: { chart: Chart }) {
  zoom = useZoom('day');
  return (
    <Stack
      charts={[chart]}
      switches={useSwitches()}
      {...{ length: 120, zoom, stepMinutes: 1, ticks: TICKS, first: 0, last: 119 }}
      {...{ timeOf: String, longestSpan: '', present: 500 }}
      rowsAt={() => []}
      spanText={() => ''}
    />
  );
}

describe('a spike', () => {
  /** Two hours with 0.4 kW, with a minute of 3 kW after 30 minutes, or later. */
  const spiked = (at = 30, change = {}): Chart => {
    const values = Array.from({ length: 121 }, (_, index) => (index === at ? 3 : 0.4));
    return {
      keys: [
        { place: 'grid', name: '買電', side: 'up' },
        { place: 'sold', name: '売電', side: 'down' },
      ],
      ...{ unit: 'kW', height: 9, write: (value) => value.toFixed(2) },
      series: [
        { color: '--grid', below: '--sold', values, spikes: [{ from: at, to: at + 1 }], ...change },
      ],
      scaleOf: (from, to, { side }, isClose) =>
        signedPowerScale(
          values
            .map((value, index) => (index === at && !isClose ? null : value * 1000))
            .slice(from, to),
          side,
        ),
    };
  };
  const open = (chart: Chart) =>
    act(async () => {
      render(<Long chart={chart} />);
    });
  const written = () =>
    [...document.querySelectorAll('[class*=_number_]')].map(({ textContent }) => textContent);
  const breaks = () => document.querySelectorAll('[class*=_break_]').length;
  const last = () => [drawn.at(-1)?.scale.max, drawn.at(-1)?.top];

  it('is cut off, with its value in the room that the plot makes for it', async () => {
    await open(spiked());
    expect(last()).toEqual([0.5, 1.25]);
    expect([written(), breaks()]).toEqual([['3.00'], 1]);
    // The line itself keeps its value.
    expect(drawn.at(-1)?.series[0]?.values[30]).toBe(3);
  });

  it('has its dot at the edge and not beyond it, and its value is only beside that', async () => {
    await open(spiked());
    const slider = screen.getByRole('slider');
    fireEvent.keyDown(slider, { key: 'Home' });
    for (let i = 0; i < 3; i++) fireEvent.keyDown(slider, { key: 'PageUp' });
    const dot = document.querySelector<HTMLElement>('[class*=_dot_]');
    expect(dot?.style.top).toBe('calc(0% + 1.25rem)');
    expect(document.querySelector('[class*=_number_][data-covered]')).not.toBeNull();
  });

  it('is shown as high as it is within an hour or less', async () => {
    await open(spiked());
    act(() => zoom.settle({ from: 0, to: 61 }));
    expect([last(), written()]).toEqual([[0.5, 1.25], ['3.00']]);
    act(() => zoom.settle({ from: 0, to: 60 }));
    expect([last(), written(), breaks()]).toEqual([[3, 0.5], [], 0]);
    // Without it, there is nothing to say.
    act(() => zoom.settle({ from: 40, to: 120 }));
    expect([last(), written(), breaks()]).toEqual([[0.5, 0.5], [], 0]);
  });

  it('changes neither the scale nor the room while a finger moves', async () => {
    await open(spiked());
    act(() => zoom.move({ from: 10, to: 50 }));
    expect([last(), written()]).toEqual([[0.5, 1.25], ['3.00']]);
    act(() => zoom.settle({ from: 10, to: 50 }));
    expect(last()).toEqual([3, 0.5]);
    act(() => zoom.settle({ from: 40, to: 110 }));
    // Into sight, where its value has no room yet.
    act(() => zoom.move({ from: 20, to: 90 }));
    expect([last(), written(), breaks()]).toEqual([[0.5, 0.5], [], 1]);
    act(() => zoom.settle({ from: 20, to: 90 }));
    expect([last(), written()]).toEqual([[0.5, 1.25], ['3.00']]);
  });

  it('is not missing where only the other direction is shown', async () => {
    await open(spiked());
    fireEvent.click(screen.getByRole('button', { name: '買電を表示' }));
    expect([last(), written(), breaks()]).toEqual([[0, 0.5], [], 0]);
    fireEvent.click(screen.getByRole('button', { name: '買電を表示' }));
    fireEvent.click(screen.getByRole('button', { name: '売電を表示' }));
    expect([last(), written(), breaks()]).toEqual([[0.5, 1.25], ['3.00'], 1]);
  });
});

describe('the keys of a legend', () => {
  const POWER: Chart = {
    keys: [
      { place: 'solar', name: '発電' },
      { place: 'house', name: '消費' },
    ],
    unit: 'kW',
    height: 9,
    series: [
      { color: '--solar', values: Array(20).fill(1) },
      { color: '--house', values: Array(20).fill(8) },
    ],
    scaleOf: (_from, _to, { has }) => ({ max: has[1] ? 10 : 1, interval: 1 }),
  };
  /** Bought in the first ten minutes, sold in the others. */
  const GRID: Chart = {
    keys: [
      { place: 'grid', name: '買電', side: 'up' },
      { place: 'sold', name: '売電', side: 'down' },
    ],
    unit: 'kW',
    height: 9,
    series: [
      {
        ...{ color: '--grid', below: '--sold' },
        values: Array.from({ length: 20 }, (_, index) => (index < 10 ? 3 : -1)),
      },
    ],
    scaleOf: (_from, _to, { side }) => signedPowerScale([3000, -1000], side),
  };
  const key = (name: string) => screen.getByRole('button', { name: `${name}を表示` });
  const dots = () =>
    [...document.querySelectorAll<HTMLElement>('[class*=_dot_]')].map(
      ({ style }) => style.background,
    );
  const shown = async () => {
    await act(async () => {
      render(<Shown lanes={[]} charts={[POWER, GRID]} />);
    });
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'End' });
    drawn.length = 0;
  };

  it('are only to look at if there is a single one', async () => {
    await show([]);
    expect(screen.queryAllByRole('button')).toEqual([]);
  });

  it('are buttons beside the slider, and not in it', async () => {
    await shown();
    const keys = screen.getAllByRole('button').filter((button) => button.ariaPressed !== null);
    expect(keys.map((button) => button.getAttribute('aria-label'))).toEqual([
      ...['発電を表示', '消費を表示', '買電を表示', '売電を表示'],
    ]);
    expect(keys.every((button) => button.closest('[role=slider], [aria-hidden]') === null)).toBe(
      true,
    );
  });

  it('take a line away with its dot, and the scale fits what is left', async () => {
    await shown();
    expect(dots()).toEqual(['var(--solar)', 'var(--house)', 'var(--sold)']);
    fireEvent.click(key('消費'));
    expect(key('消費').getAttribute('aria-pressed')).toBe('false');
    expect(dots()).toEqual(['var(--solar)', 'var(--sold)']);
    // The other chart is not drawn again.
    expect(drawn.map(({ series, scale }) => [series.length, scale.max])).toEqual([[1, 1]]);
    // What is read is still there.
    expect(screen.getByRole('slider').getAttribute('aria-valuetext')).toBeTruthy();
    fireEvent.click(key('消費'));
    expect(drawn.at(-1)?.scale.max).toBe(10);
  });

  it('cannot all be off', async () => {
    await shown();
    fireEvent.click(key('消費'));
    expect(key('発電').getAttribute('aria-disabled')).toBe('true');
    expect(key('消費').hasAttribute('aria-disabled')).toBe(false);
    drawn.length = 0;
    fireEvent.click(key('発電'));
    expect(key('発電').getAttribute('aria-pressed')).toBe('true');
    expect(drawn).toEqual([]);
  });

  it('end the scale at 0 if one direction is off, and leave the values as they are', async () => {
    await shown();
    fireEvent.click(key('売電'));
    // Nothing becomes 0. The line on the other side is outside of the plot.
    expect(drawn.map(({ series, scale }) => [series, scale.min, scale.max])).toEqual([
      [GRID.series.map((one) => ({ ...one, above: '--grid', below: '--grid' })), 0, 3],
    ]);
    // It was sold there.
    expect(dots()).toEqual(['var(--solar)', 'var(--house)']);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    expect(dots()).toEqual(['var(--solar)', 'var(--house)', 'var(--grid)']);
  });

  it('draw nothing again while the position moves', async () => {
    await shown();
    fireEvent.click(key('売電'));
    drawn.length = 0;
    for (let i = 0; i < 3; i++) {
      fireEvent.keyDown(screen.getByRole('slider'), { key: 'ArrowLeft' });
    }
    expect(drawn).toEqual([]);
  });
});
