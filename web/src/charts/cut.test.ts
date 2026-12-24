import { describe, expect, it } from 'vitest';
import { cutIn, placed } from './cut';

describe('what is cut off', () => {
  const [solar, house, grid] = ['--solar', '--house', '--grid'] as const;

  it('is each bar beyond the scale, those of one place together', () => {
    const series = [
      { color: solar, values: [3, 9, 9, null] },
      { color: house, values: [4, 8, 1, 7] },
    ];
    expect(cutIn(series, { max: 4, interval: 1 })).toEqual([
      {
        ...{ index: 1, side: 'up', from: 1, to: 2 },
        values: [
          { color: solar, value: 9 },
          { color: house, value: 8 },
        ],
      },
      // Only the one on the left, and only the one on the right.
      { index: 2, side: 'up', from: 2, to: 2.5, values: [{ color: solar, value: 9 }] },
      { index: 3, side: 'up', from: 3.5, to: 4, values: [{ color: house, value: 7 }] },
    ]);
  });

  it('is at all of its place beside another period, which has its value there as well', () => {
    const series = [
      { color: solar, values: [9, 9] },
      { color: solar, values: [1, 8], isPale: true },
    ];
    const cuts = cutIn(series, { max: 4, interval: 1 });
    expect(cuts.map(({ from, to, values }) => [from, to, values])).toEqual([
      [0, 1, [{ color: solar, value: 9 }]],
      [
        ...[1, 2],
        [
          { color: solar, value: 9 },
          { color: solar, value: 8, isPale: true },
        ],
      ],
    ]);
  });

  it('is on its own side of 0', () => {
    const series = [
      { color: grid, values: [5, 1, 5], side: 'up' as const },
      { color: grid, values: [2, 3, 3], side: 'down' as const },
    ];
    const cuts = cutIn(series, { min: -2, max: 4, interval: 1 });
    expect(cuts.map(({ index, side, values }) => [index, side, values[0]?.value])).toEqual([
      [0, 'up', 5],
      [1, 'down', 3],
      [2, 'up', 5],
      [2, 'down', 3],
    ]);
    expect(cuts.map(({ from, to }) => to - from)).toEqual([1, 1, 1, 1]);
  });
});

describe('the place of a value', () => {
  const place = (labels: [at: number, width: number, value?: number][], start = 3, end = 20) =>
    placed(
      labels.map(([at, width, value = 1]) => ({ at, width, value })),
      start,
      end,
    );

  it('is in the middle of its bar', () => {
    expect(place([[10, 4]])).toEqual([8]);
    expect(place([])).toEqual([]);
  });

  it('stays between the ends', () => {
    expect(place([[3.5, 4]])).toEqual([3]);
    expect(place([[19.5, 4]])).toEqual([16]);
  });

  it('gives way to the one before it', () => {
    const [first, second] = place([
      [10, 2],
      [11, 2],
    ]);
    expect(first).toBe(9);
    expect(second).toBe(11.375);
  });

  it('leaves room for the ones after it at the end', () => {
    const lefts = place([
      [18, 2],
      [18.5, 2],
      [19, 2],
    ]);
    expect(lefts).toEqual([20 - 6.75, 20 - 4.375, 20 - 2]);
  });

  it('is nowhere if there is not enough room, first for the lowest', () => {
    const all: [number, number, number][] = [
      [4, 6, 7],
      [10, 6, 5],
      [18, 6, 9],
    ];
    expect(place(all)).toEqual([3, null, 14]);
    expect(place(all, 0, 5)).toEqual([null, null, null]);
  });
});
