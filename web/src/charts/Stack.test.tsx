import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { beforeAll, expect, it, vi } from 'vitest';
import type { Lane } from './markTypes';
import { type Chart, Stack } from './Stack';
import { useZoom } from './useZoom';

// jsdom has no canvas.
vi.mock('./LineChart', () => ({ default: () => null }));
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

function Shown({ lanes }: { lanes: readonly Lane[] }) {
  return (
    <Stack
      charts={[CHART]}
      length={20}
      zoom={useZoom('day')}
      stepMinutes={1}
      ticks={[]}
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
    [undefined, '5.75rem'],
    // 2 of 4, which is that of the second ten minutes.
    ['true', '4rem'],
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
