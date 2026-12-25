import { describe, expect, it } from 'vitest';
import { colorAt } from './meaning';
import { type Bars, barOption, lineOption, near, toPoints } from './option';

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
      ...{ stepMinutes: 1 },
      view: { from: 0, to: 1380 },
      ticks: [
        { at: 0, label: '0時' },
        { at: 1380, label: '24時' },
      ],
      scale: { max: 6, interval: 2 },
      hasHours: true,
    },
    { color: (name) => `[${name}]`, font: 'f', fontSize: 12, rem: 20, px: 1, height: 200 },
  );
  const [series] = option.series as { lineStyle: { color: string }; connectNulls?: boolean }[];
  expect(series?.lineStyle.color).toBe('[--solar]');
  expect(series?.connectNulls ?? false).toBe(false);
  // Where the dots and the line of the readout expect the values, also with large text.
  expect(option.grid).toMatchObject({ left: 42.5, right: 20, top: 10, bottom: 30 });
  // As long as the day really is.
  expect(option.xAxis).toMatchObject({ min: 0, max: 1380 });
});

it('draws an average as a level line over all of its time', () => {
  // The value of the last hour before a gap also ends with it.
  expect(toPoints([1, 2, null, 4], 60, 'average')).toEqual([
    [0, 1],
    [60, 2],
    [120, 2],
    [120, null],
    [180, 4],
    [240, 4],
  ]);
});

it('draws the charge of a step at its end, where it was measured', () => {
  expect(toPoints([1, 2], 60, 'end')).toEqual([
    [60, 1],
    [120, 2],
  ]);
});

it('goes both ways from 0, which stands out', () => {
  const option = lineOption(
    {
      series: [{ color: '--grid', values: [1], meaning: 'average' }],
      ...{ stepMinutes: 60 },
      view: { from: 0, to: 1440 },
      ticks: [
        { at: 0, label: '' },
        { at: 600, label: '' },
      ],
      scale: { min: -2, max: 1, interval: 1 },
      hasHours: false,
      hasTickLines: true,
    },
    { color: (name) => name, font: 'f', fontSize: 12, rem: 16, px: 1, height: 160 },
  );
  expect(option.yAxis).toMatchObject({
    min: -2,
    max: 1,
    splitLine: {
      lineStyle: { color: ['--border', '--border', '--border-control', '--border'] },
    },
  });
  // The side says the direction.
  const { axisLabel } = option.yAxis as { axisLabel: { formatter: (value: number) => string } };
  expect([-2, 0, 1].map(axisLabel.formatter)).toEqual(['2', '0', '1']);
  // At the left edge, there is one already.
  expect(option.xAxis).toMatchObject({
    splitLine: { show: true, showMinLine: false, showMaxLine: true },
  });
  expect((option.series as { step?: string }[])[0]?.step).toBe('end');
});

it('has another colour on one side of 0, also in its area and in a dot', () => {
  const styleOf = (sides: { above?: '--sold'; below?: '--discharged' }) => {
    const { series } = lineOption(
      {
        series: [{ color: '--grid', ...sides, values: [2, null, 0, null, -1], isArea: true }],
        ...{ stepMinutes: 1, view: { from: 0, to: 5 }, ticks: [] },
        // 10 pixels in a rem: the plot goes from 5 to 95, and 0 is at 65.
        ...{ scale: { min: -1, max: 2, interval: 1 }, hasHours: false },
      },
      { color: (name) => name, font: 'f', fontSize: 12, rem: 10, px: 1, height: 100 },
    );
    type Colored = { itemStyle: { color: string } };
    const [line] = series as {
      lineStyle: { color: unknown };
      areaStyle: { color: unknown };
      data: (Colored | unknown[])[];
    }[];
    expect(line?.areaStyle.color).toEqual(line?.lineStyle.color);
    const dots = line?.data.flatMap((point) => ('itemStyle' in point ? [point] : []));
    return { color: line?.lineStyle.color, dots: dots?.map(({ itemStyle }) => itemStyle.color) };
  };
  expect(styleOf({})).toEqual({ color: '--grid', dots: ['--grid', '--grid', '--grid'] });
  // Beside the line along 0, which is 2 pixels wide and has the usual colour.
  const change = (offset: number, upper: string, lower: string) =>
    expect.objectContaining({
      ...{ y: 0, y2: 100, global: true },
      colorStops: [
        { offset: 0, color: upper },
        { offset, color: upper },
        { offset, color: lower },
        { offset: 1, color: lower },
      ],
    });
  expect(styleOf({ above: '--sold' })).toEqual({
    color: change(0.64, '--sold', '--grid'),
    dots: ['--sold', '--grid', '--grid'],
  });
  expect(styleOf({ below: '--discharged' })).toEqual({
    color: change(0.66, '--grid', '--discharged'),
    dots: ['--grid', '--grid', '--discharged'],
  });
  // What is shown as 0.00 kW is neither, as in its name.
  const both = { color: '--grid', above: '--sold', below: '--discharged', values: [] } as const;
  expect([0.005, 0.004, -0.004, -0.005].map((value) => colorAt(both, value))).toEqual([
    ...['--sold', '--grid', '--grid', '--discharged'],
  ]);
});

it('draws only what is visible, and goes on to the next value on each side', () => {
  const points = toPoints([1, 2, 3, null, 5, 6, 7], 1, 'moment', 100);
  expect(points[0]).toEqual([100, 1]);
  const at = (from: number, to: number) =>
    near(points, { from, to }).map((point) => (Array.isArray(point) ? point[0] : point.value[0]));
  expect(at(101.5, 104)).toEqual([101, 102, 103, 104, 105]);
  expect(at(0, 200)).toHaveLength(7);
  expect(at(100, 101)).toEqual([100, 101, 102]);
  // Before the first one, and after the last one. A line must not lead there from the wrong side.
  expect(at(20, 50)).toEqual([100]);
  expect(at(150, 180)).toEqual([106]);
});

it('has a line at the first and the last time, unless they are at the edges', () => {
  const edges = (from: number, to: number) => {
    const theme = {
      color: (name: string) => name,
      font: 'f',
      fontSize: 12,
      rem: 16,
      px: 1,
      height: 160,
    };
    const lines = {
      ...{ series: [], stepMinutes: 1, scale: { max: 1, interval: 1 }, hasHours: true },
      ...{ view: { from, to }, hasTickLines: true },
      ticks: [60, 120].map((at) => ({ at, label: '' })),
    };
    const { splitLine } = lineOption(lines, theme).xAxis as {
      splitLine: { showMinLine: boolean; showMaxLine: boolean };
    };
    return [splitLine.showMinLine, splitLine.showMaxLine];
  };
  expect(edges(60, 120)).toEqual([false, false]);
  expect(edges(50, 130)).toEqual([true, true]);
});

it('has a stronger line where a day begins, whether or not the first one is drawn', () => {
  const colors = (from: number) => {
    const theme = {
      color: (name: string) => name,
      font: 'f',
      fontSize: 12,
      rem: 16,
      px: 1,
      height: 160,
    };
    const ticks = [720, 1440, 2160].map((at) => ({ at, label: '', isDay: at === 1440 }));
    const lines = {
      ...{ series: [], stepMinutes: 1, scale: { max: 1, interval: 1 }, hasHours: true },
      ...{ view: { from, to: 2200 }, ticks, hasTickLines: true },
    };
    const { splitLine } = lineOption(lines, theme).xAxis as {
      splitLine: { lineStyle: { color: string[] } };
    };
    return splitLine.lineStyle.color;
  };
  expect(colors(700)).toEqual(['--border', '--border-control', '--border']);
  expect(colors(720)).toEqual(['--border-control', '--border']);
});

it('draws an average that has begun before what is visible', () => {
  const points = toPoints([1, 2, 3], 60, 'average', 1440);
  expect(near(points, { from: 1510, to: 1530 })).toEqual([
    [1500, 2],
    [1560, 3],
  ]);
});

it('draws a line of another period with its own steps, behind and with dashes', () => {
  const { series } = lineOption(
    {
      series: [
        { color: '--solar', values: [1, 2] },
        { color: '--solar', values: [3, 4], meaning: 'average', isPale: true, stepMinutes: 15 },
      ],
      ...{ stepMinutes: 1, offset: 10, ticks: [], view: { from: 0, to: 60 } },
      ...{ scale: { max: 4, interval: 1 }, hasHours: false },
    },
    { color: (name) => name, font: 'f', fontSize: 12, rem: 16, px: 1, height: 160 },
  );
  const [line, pale] = series as { data: unknown[]; z?: number; lineStyle: { type?: unknown } }[];
  expect(line?.data).toEqual([
    [10, 1],
    [11, 2],
  ]);
  // From the start of the axis on, whatever part of it the other one is.
  expect(pale?.data).toEqual([
    [0, 3],
    [15, 4],
    [30, 4],
  ]);
  expect([line?.lineStyle.type, line?.z, pale?.z]).toEqual([undefined, undefined, 1]);
  expect(pale?.lineStyle.type).toBeDefined();
});

describe('bars', () => {
  const theme = {
    color: (name: string) => name,
    font: 'f',
    fontSize: 12,
    rem: 16,
    px: 1,
    height: 160,
  };
  const option = (change: Partial<Bars>) =>
    barOption(
      { series: [], count: 3, lines: [], scale: { max: 1, interval: 1 }, left: 2.75, ...change },
      theme,
    );
  type Drawn = { data: unknown[]; stack?: string; itemStyle: { borderRadius: number[] } };

  it('are beside each other, and end round only where their value is', () => {
    const { series } = option({
      series: [
        { color: '--solar', values: [1, null, 0] },
        { color: '--house', values: [2, 3, 4] },
      ],
      scale: { max: 4, interval: 1 },
    });
    const [solar, house] = series as Drawn[];
    // What is not known is no bar, and not one of nothing.
    expect(solar?.data).toEqual([1, null, 0]);
    expect([solar?.stack, house?.stack]).toEqual([undefined, undefined]);
    expect(solar?.itemStyle.borderRadius).toEqual([4, 4, 0, 0]);
  });

  it('have no outline of another period where that had nothing', () => {
    const values = [2, 0, null];
    const { series } = option({
      series: [
        { color: '--grid', values, side: 'down' },
        { color: '--grid', values, side: 'down', isPale: true },
      ],
      scale: { min: -4, max: 4, interval: 1 },
    });
    const [own, pale] = (series as Drawn[]).map(({ data }) => data.slice(1));
    expect(pale).toEqual([null, null]);
    expect(own).not.toEqual(pale);
  });

  it('go up and down from 0 at the same place', () => {
    const { series } = option({
      series: [
        { color: '--grid', values: [1, null], side: 'up' },
        { color: '--grid', values: [2, null], side: 'down' },
      ],
      scale: { min: -2, max: 1, interval: 1 },
    });
    const [up, down] = series as Drawn[];
    expect([up?.data, down?.data]).toEqual([
      [1, null],
      [-2, null],
    ]);
    expect(up?.stack).toBe(down?.stack);
    expect(up?.stack).toBeDefined();
    expect(down?.itemStyle.borderRadius).toEqual([0, 0, 4, 4]);
  });

  it('go to the edge and have no end there if they are cut off', () => {
    const cut = (value: number) => ({ value, itemStyle: { borderRadius: 0 } });
    const { series, grid } = option({
      series: [
        { color: '--grid', values: [9, 3, 1], side: 'up' },
        { color: '--grid', values: [2, 9, 3], side: 'down' },
      ],
      scale: { min: -2, max: 3, interval: 1 },
      ...{ top: 1.25, bottom: 1.5 },
    });
    expect((series as Drawn[]).map(({ data }) => data)).toEqual([
      [cut(3), 3, 1],
      [-2, cut(-2), cut(-2)],
    ]);
    expect(grid).toMatchObject({ top: 1.25 * theme.rem, bottom: 1.5 * theme.rem });
  });

  it('are in front of the pale and wider ones of another period, at the same place', () => {
    const { series, xAxis } = option({
      series: [
        { color: '--grid', values: [1], side: 'up' },
        { color: '--grid', values: [1], side: 'down' },
        { color: '--grid', values: [2], side: 'up', isPale: true },
      ],
      scale: { min: -2, max: 2, interval: 1 },
    });
    type Compared = Drawn & { xAxisIndex?: number; z?: number; barMaxWidth: number };
    const [up, down, pale] = series as Compared[];
    expect(xAxis).toHaveLength(2);
    // What has the same name would be on top of each other.
    expect(up?.stack).toBe(down?.stack);
    expect(pale?.stack).not.toBe(up?.stack);
    expect([up?.xAxisIndex, pale?.xAxisIndex, pale?.z]).toEqual([undefined, 1, 1]);
    expect(pale?.barMaxWidth).toBe(2 * (up?.barMaxWidth ?? 0));
    expect(pale?.itemStyle).toMatchObject({
      ...{ color: '--grid4d', borderColor: '--grid', borderWidth: 1 },
    });
    expect(option({ series: [{ color: '--grid', values: [1] }] }).xAxis).toHaveLength(1);
  });

  it('have a place each, also those to come, and room for long numbers', () => {
    const { xAxis, grid } = option({ count: 4, lines: [2] });
    const [{ data, splitLine }] = xAxis as [
      { data: unknown[]; splitLine: { interval: (index: number) => boolean } },
    ];
    expect(data).toHaveLength(4);
    expect([0, 1, 2, 3].map(splitLine.interval)).toEqual([false, false, true, false]);
    expect(grid).toMatchObject({ left: 44, right: 16, top: 8, bottom: 8 });
  });
});
