import { act, render } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';
import { followAppearance } from '../appearance';
import LineChart from './LineChart';
import type { Lines } from './option';

const { init } = vi.hoisted(() => ({ init: vi.fn() }));
vi.mock('echarts/core', () => ({ init, use: () => {} }));

/** What the page looks like, and who wants to know about changes. */
let queries: { text: string; matches: boolean; listeners: Set<() => void> }[];
let resized: () => void;
/** Of the chart. 0 while the page does not show it. */
let height: number;
const charts: Record<
  'setOption' | 'resize' | 'dispose' | 'isDisposed',
  ReturnType<typeof vi.fn>
>[] = [];

beforeEach(() => {
  queries = [];
  charts.length = 0;
  height = 200;
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(() => height);
  init.mockImplementation(() => {
    let isDisposed = false;
    const chart = {
      setOption: vi.fn(),
      resize: vi.fn(),
      dispose: vi.fn(() => {
        isDisposed = true;
      }),
      isDisposed: vi.fn(() => isDisposed),
    };
    charts.push(chart);
    return chart;
  });
  let isDark = false;
  vi.stubGlobal('matchMedia', (text: string) => {
    const listeners = new Set<() => void>();
    const query = {
      text,
      listeners,
      get matches() {
        return text.includes('dark') && isDark;
      },
    };
    queries.push(query);
    return Object.assign(query, {
      addEventListener: (_: string, listener: () => void) => listeners.add(listener),
      removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
      become: (dark: boolean) => {
        isDark = dark;
      },
    });
  });
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(callback: () => void) {
        resized = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
});

const lines: Lines = {
  series: [{ color: '--solar', values: [1, 2] }],
  stepMinutes: 1,
  view: { from: 0, to: 1440 },
  ticks: [{ at: 0, label: '0時' }],
  scale: { max: 1, interval: 0.5 },
  hasHours: true,
};
const change = (text: string) =>
  act(() => {
    for (const query of queries) {
      if (query.text.includes(text)) for (const listener of query.listeners) listener();
    }
  });

it('is painted for the width of the paper before it is printed', () => {
  render(<LineChart {...lines} />);
  const [chart] = charts;
  const { matchMedia: before } = window;
  vi.stubGlobal('matchMedia', (text: string) => ({ ...before(text), matches: text === 'print' }));
  change('print');
  expect(chart?.resize).toHaveBeenCalledTimes(1);
  expect(chart?.setOption).toHaveBeenCalledTimes(2);
  const [resized, drawn] = [chart?.resize, chart?.setOption].map(
    (called) => called?.mock.invocationCallOrder.at(-1) ?? 0,
  );
  expect(resized).toBeLessThan(drawn ?? 0);
});

it('is drawn again only when there is something new', () => {
  const { rerender } = render(<LineChart {...lines} />);
  expect(charts).toHaveLength(1);
  expect(charts[0]?.setOption).toHaveBeenCalledTimes(1);
  rerender(<LineChart {...lines} />);
  expect(charts[0]?.setOption).toHaveBeenCalledTimes(1);
  rerender(<LineChart {...lines} series={[{ color: '--solar', values: [1, 2, 3] }]} />);
  expect(charts[0]?.setOption).toHaveBeenCalledTimes(2);
  expect(charts).toHaveLength(1);
});

it('waits while it is hidden, and is right when it is back', () => {
  const { rerender } = render(<LineChart {...lines} />);
  const [chart] = charts;
  const show = (now: number) => {
    height = now;
    resized();
  };
  show(0);
  expect(chart?.resize, 'to a size that it does not have').not.toHaveBeenCalled();
  expect(chart?.setOption).toHaveBeenCalledTimes(1);
  show(200);
  expect(chart?.setOption, 'it is still the same').toHaveBeenCalledTimes(1);

  show(0);
  rerender(<LineChart {...lines} series={[{ color: '--solar', values: [1, 2, 3] }]} />);
  expect(chart?.setOption).toHaveBeenCalledTimes(1);
  show(200);
  expect(chart?.setOption, 'with what came in the meantime').toHaveBeenCalledTimes(2);
});

it('is not painted for paper while it is hidden, but when it is back', () => {
  render(<LineChart {...lines} />);
  const [chart] = charts;
  const { matchMedia: before } = window;
  height = 0;
  vi.stubGlobal('matchMedia', (text: string) => ({ ...before(text), matches: text === 'print' }));
  change('print');
  expect(chart?.resize).not.toHaveBeenCalled();
  expect(chart?.setOption).toHaveBeenCalledTimes(1);
  height = 200;
  resized();
  expect(chart?.resize).toHaveBeenCalledTimes(1);
  expect(chart?.setOption).toHaveBeenCalledTimes(2);
});

it('is drawn as soon as it is shown for the first time', () => {
  height = 0;
  render(<LineChart {...lines} />);
  expect(charts[0]?.setOption).not.toHaveBeenCalled();
  height = 200;
  resized();
  expect(charts[0]?.setOption).toHaveBeenCalledTimes(1);
});

it('follows the colour scheme, its size and the resolution', () => {
  const { unmount } = render(<LineChart {...lines} />);
  const stop = followAppearance();
  act(() => (matchMedia('') as unknown as { become: (dark: boolean) => void }).become(true));
  change('dark');
  stop();
  expect(charts[0]?.setOption).toHaveBeenCalledTimes(2);

  resized();
  expect(charts[0]?.resize).toHaveBeenCalledTimes(1);
  expect(charts[0]?.setOption, 'nothing in it depends on the width').toHaveBeenCalledTimes(2);
  height = 300;
  resized();
  expect(charts[0]?.setOption, 'where a colour changes is a height').toHaveBeenCalledTimes(3);

  vi.stubGlobal('devicePixelRatio', 3);
  change('resolution');
  expect(charts).toHaveLength(2);
  expect(charts[0]?.dispose).toHaveBeenCalledTimes(1);
  expect(charts[1]?.setOption).toHaveBeenCalledTimes(1);
  expect(init.mock.lastCall?.[2]).toEqual({ devicePixelRatio: 3 });

  unmount();
  expect(charts[1]?.dispose).toHaveBeenCalledTimes(1);
});
