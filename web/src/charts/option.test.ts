import { expect, it } from 'vitest';
import { lineOption, toPoints } from './option';

it('interrupts a line where nothing was measured', () => {
  expect(toPoints([1, 2, null, 3, 4], 1)).toEqual([
    [0, 1],
    [1, 2],
    [2, null],
    [3, 3],
    [4, 4],
  ]);
});

it('draws a dot for a value without neighbours, which would be no line', () => {
  const dot = (value: [number, number]) => ({ value, symbol: 'circle', symbolSize: 3 });
  expect(toPoints([1, null, 2, null], 15)).toEqual([
    dot([0, 1]),
    [15, null],
    dot([30, 2]),
    [45, null],
  ]);
});

it('takes its colours from the style sheets and does not join over gaps', () => {
  const option = lineOption(
    {
      series: [{ color: '--solar', values: [1, null, 0], isArea: true }],
      stepMinutes: 1,
      ticks: [
        { at: 0, label: '0時' },
        { at: 1380, label: '24時' },
      ],
      scale: { max: 6, interval: 2 },
      hasHours: true,
    },
    { color: (name) => `[${name}]`, font: 'f', fontSize: 12, rem: 20 },
  );
  const [series] = option.series as { lineStyle: { color: string }; connectNulls?: boolean }[];
  expect(series?.lineStyle.color).toBe('[--solar]');
  expect(series?.connectNulls ?? false).toBe(false);
  // Where the dots and the line of the readout expect the values, also with large text.
  expect(option.grid).toMatchObject({ left: 42.5, right: 20, top: 10, bottom: 30 });
  // As long as the day really is.
  expect(option.xAxis).toMatchObject({ min: 0, max: 1380 });
});
