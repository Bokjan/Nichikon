import { describe, expect, it } from 'vitest';
import { cutIn, cutLines, placed, withoutSpikes } from './cut';
import type { Series } from './option';

describe('what is cut off', () => {
  const [solar, house, grid] = ['--solar', '--house', '--grid'] as const;

  it('is each bar beyond the scale, those of one place together', () => {
    const series = [
      { color: solar, values: [3, 9, 9, null] },
      { color: house, values: [4, 8, 1, 7] },
    ];
    expect(cutIn(series, { max: 4, interval: 1 })).toEqual([
      {
        ...{ at: 1.5, side: 'up', from: 1, to: 2 },
        values: [
          { color: solar, value: 9 },
          { color: house, value: 8 },
        ],
      },
      // Only the one on the left, and only the one on the right.
      { at: 2.5, side: 'up', from: 2, to: 2.5, values: [{ color: solar, value: 9 }] },
      { at: 3.5, side: 'up', from: 3.5, to: 4, values: [{ color: house, value: 7 }] },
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
    expect(cuts.map(({ at, side, values }) => [at, side, values[0]?.value])).toEqual([
      [0.5, 'up', 5],
      [1.5, 'down', 3],
      [2.5, 'up', 5],
      [2.5, 'down', 3],
    ]);
    expect(cuts.map(({ from, to }) => to - from)).toEqual([1, 1, 1, 1]);
  });
});

describe('a line that is cut off', () => {
  const line = (values: (number | null)[], spikes: Series['spikes'], change = {}): Series => ({
    ...{ color: '--grid', values, ...change },
    ...(spikes && { spikes }),
  });
  const cut = (series: Series[], view = { from: 0, to: 400 }, offset = 0) =>
    cutLines({ series, scale: { min: -1, max: 1, interval: 1 }, view, stepMinutes: 1, offset });
  const at = (step: number, values: number[]) => [...Array(step).fill(0), ...values, 0];

  it('is one only at a spike that is higher than the scale, with its highest value', () => {
    expect(cut([line(at(9, [2, 3, 0.5]), [{ from: 9, to: 12 }])])).toEqual([
      // From where it leaves the scale to where it is back.
      {
        side: 'up',
        at: (8.5 + 10.8) / 2,
        from: 8.5,
        to: 10.8,
        values: [{ color: '--grid', value: 3 }],
      },
    ]);
    expect(cut([line(at(9, [1]), [{ from: 9, to: 10 }])])).toEqual([]);
    expect(cut([line(at(9, [3]), undefined)])).toEqual([]);
    // Without anything beside it.
    expect(cut([line([null, 3, null], [{ from: 1, to: 2 }])])[0]).toMatchObject({ from: 1, to: 1 });
  });

  it('has its sign only where that is visible', () => {
    const series = [line(at(9, [3]), [{ from: 9, to: 10 }])];
    expect(cut(series, { from: 20, to: 60 })).toEqual([]);
    expect(cut(series, { from: 20, to: 60 }, 30)[0]?.at).toBeCloseTo(39);
  });

  it('has one sign together with that of the other period nearby, each with its value', () => {
    const own = line(at(60, [3]), [{ from: 60, to: 61 }]);
    const pale = (step: number) =>
      line(at(step, [2, 4]), [{ from: step, to: step + 2 }], { isPale: true, stepMinutes: 1 });
    expect(cut([pale(62), own]).map(({ values }) => values)).toEqual([
      [
        { color: '--grid', value: 3 },
        { color: '--grid', value: 4, isPale: true },
      ],
    ]);
    expect(cut([pale(200), own]).map(({ values }) => values.length)).toEqual([1, 1]);
  });

  it('does not count for the scale there, and all others do', () => {
    expect(withoutSpikes([1, 9, 9, 2], [{ from: 1, to: 3 }])).toEqual([1, null, null, 2]);
    expect(withoutSpikes([1, 9], [])).toEqual([1, 9]);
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
