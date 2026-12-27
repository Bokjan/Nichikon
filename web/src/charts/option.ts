import type { BarSeriesOption, LineSeriesOption } from 'echarts/charts';
import type { GridComponentOption } from 'echarts/components';
import type { ComposeOption } from 'echarts/core';
import type { Scale, Side, Tick } from './axis';
import { limitOf } from './cut';
import { HOURS_HEIGHT, NO_HOURS_HEIGHT, PLOT } from './geometry';
import { colorAt, type Meaning, PLACE } from './meaning';
import type { Span } from './span';

export type Option = ComposeOption<GridComponentOption | LineSeriesOption | BarSeriesOption>;

/** Name of a colour in tokens.css. It stands for the same thing everywhere. */
export type Color = '--solar' | '--house' | '--grid' | '--sold' | '--battery' | '--discharged';

/** From one step up to another one, which does not belong to it. */
export interface Steps {
  readonly from: number;
  readonly to: number;
}

export interface Series {
  readonly color: Color;
  /** For something that goes both ways: the colour of what is above 0 or below it, if that is another one. */
  readonly above?: Color;
  readonly below?: Color;
  /** One for each step. `null` interrupts the line. */
  readonly values: readonly (number | null)[];
  /** Also fills the area between it and 0, lightly. */
  readonly isArea?: boolean;
  readonly meaning?: Meaning;
  /** Of another period, to compare with. It lies behind the others, and stays pale. */
  readonly isPale?: boolean;
  /** How long its steps are, from the start of the axis on, if that is something of its own. */
  readonly stepMinutes?: number;
  /**
   * Steps above 0 that do not count for the scale. A line that goes beyond that there is cut off, and has its value
   * written above it.
   */
  readonly spikes?: readonly Steps[];
}

export interface Lines {
  readonly series: readonly Series[];
  readonly stepMinutes: number;
  /** When the first step begins, in minutes since the start of the axis. */
  readonly offset?: number;
  /** The visible part of the axis. What is outside of it is cut off. */
  readonly view: Span;
  /** Those that are visible. */
  readonly ticks: readonly Tick[];
  readonly scale: Scale;
  /** Whether the hours are written below it. In a stack, only the last chart has them. */
  readonly hasHours: boolean;
  /** Whether there is a line at each of the ticks, from the top to the bottom. */
  readonly hasTickLines?: boolean;
  /** Room above the plot, in rem. */
  readonly top?: number;
}

/** What a chart takes from the style sheets. A canvas does not follow them by itself. */
export interface Theme {
  readonly color: (name: string) => string;
  readonly font: string;
  readonly fontSize: number;
  /** Pixels in a rem, and in `--px`. */
  readonly rem: number;
  readonly px: number;
  /** Of the canvas, in pixels. */
  readonly height: number;
}

/** Describes lines over some time for ECharts. */
export function lineOption(lines: Lines, theme: Theme): Option {
  const { series, stepMinutes, offset = 0, view, ticks, scale, hasHours } = lines;
  const { hasTickLines = false, top } = lines;
  const bottom = hasHours ? HOURS_HEIGHT : NO_HOURS_HEIGHT;
  const text = textOf(theme);
  const line = { color: theme.color('--border'), width: 1 };
  const at = ticks.map((tick) => tick.at);
  const labels = new Map(ticks.map(({ at, label }) => [at, label]));
  // The edges are clear without a line, and the colours are only for those that there are.
  const isFirstAtEdge = at[0] === view.from;
  const colors = ticks
    .slice(isFirstAtEdge ? 1 : 0)
    .map(({ isDay }) => theme.color(isDay ? '--border-control' : '--border'));
  return {
    // Something new comes once a minute, and it is one point.
    animation: false,
    grid: gridOf(theme, bottom, PLOT.left, top),
    xAxis: {
      type: 'value',
      min: view.from,
      max: view.to,
      axisLine: { lineStyle: line, onZero: false },
      axisTick: { show: false, customValues: at },
      axisLabel: {
        ...text,
        show: hasHours,
        customValues: at,
        // With large text on a small screen, there is not enough room for all of them.
        hideOverlap: true,
        formatter: (value: number) => labels.get(value) ?? '',
      },
      splitLine: {
        show: hasTickLines,
        showMinLine: !isFirstAtEdge,
        showMaxLine: at.at(-1) !== view.to,
        lineStyle: { ...line, color: colors },
      },
    },
    yAxis: valueAxis(scale, theme),
    series: series.map((one) => {
      const { values, isArea, meaning = 'moment', isPale } = one;
      const points =
        one.stepMinutes === undefined
          ? toPoints(values, stepMinutes, meaning, offset)
          : toPoints(values, one.stepMinutes, meaning);
      const width = (isPale ? 1.5 : 2) * theme.px;
      const color = colorOf(one, lines, theme, bottom, width);
      return {
        type: 'line',
        data: near(points, view).map((point) =>
          Array.isArray(point)
            ? point
            : { ...point, itemStyle: { color: theme.color(colorAt(one, point.value[1] ?? 0)) } },
        ),
        ...(meaning === 'average' && { step: 'end' }),
        symbol: 'none',
        silent: true,
        emphasis: { disabled: true },
        // Behind the others, whatever their order.
        ...(isPale && { z: 1 }),
        lineStyle: {
          ...{ color, width },
          ...(isPale ? { type: [4, 3], opacity: PALE_LINE } : { join: 'round', cap: 'round' }),
        },
        ...(isArea && { areaStyle: { color, opacity: 0.15 } }),
      };
    }),
  };
}

/**
 * The colour of a line, which changes at 0 if it goes both ways. Along 0, where nothing flows, it has a single one
 * over all of its width.
 */
function colorOf(
  { color, above, below }: Series,
  { scale: { min = 0, max }, top = PLOT.top }: Lines,
  theme: Theme,
  bottom: number,
  width: number,
) {
  if (!above && !below) return theme.color(color);
  const { rem, height: whole } = theme;
  const zero = top * rem + ((whole - (top + bottom) * rem) * max) / (max - min);
  const change = (zero + (above ? -width / 2 : width / 2)) / whole;
  const [upper, lower] = [theme.color(above ?? color), theme.color(below ?? color)];
  return {
    ...{ type: 'linear' as const, x: 0, y: 0, x2: 0, y2: whole },
    // In pixels of the canvas, and not in parts of the line.
    global: true,
    colorStops: [
      { offset: 0, color: upper },
      { offset: change, color: upper },
      { offset: change, color: lower },
      { offset: 1, color: lower },
    ],
  };
}

/** How much of its colour a line of another period has. With less, its contrast would be below 3:1. */
const PALE_LINE = 0.85;
/** The same for the inside of a bar, at the end of a colour such as #d9551a. Its outline has all of it. */
const PALE_BAR = '4d';

/** Bars of energy, in kWh. */
export interface BarSeries {
  readonly color: Color;
  /** One for each place on the axis, and none for those to come. Not negative. */
  readonly values: readonly (number | null)[];
  /** Above or below 0, for something that goes both ways. Without it, series are beside each other. */
  readonly side?: Side;
  /**
   * Of another period, to compare with. It is a wide and pale bar behind the narrow one at the same place.
   * Then, each side of a chart has only one other series.
   */
  readonly isPale?: boolean;
}

export interface Bars {
  readonly series: readonly BarSeries[];
  /** How many places there are. */
  readonly count: number;
  /** Places before which there is a line from the top to the bottom. */
  readonly lines: readonly number[];
  readonly scale: Scale;
  /** Room for the numbers beside it, and above and below the plot, in rem. */
  readonly left: number;
  readonly top?: number;
  readonly bottom?: number;
}

/** Describes bars for ECharts. */
export function barOption(bars: Bars, theme: Theme): Option {
  const { series, count, lines, scale, left, top, bottom = NO_HOURS_HEIGHT } = bars;
  const line = { color: theme.color('--border'), width: 1 };
  const isCompared = series.some(({ isPale }) => isPale);
  const data = Array.from({ length: count }, (_, index) => index);
  const axis = {
    type: 'category' as const,
    data,
    axisLine: { show: false },
    axisTick: { show: false },
    axisLabel: { show: false },
  };
  return {
    animation: false,
    grid: gridOf(theme, bottom, left, top),
    xAxis: [
      // What they are is written below, where it leads to them.
      {
        ...axis,
        splitLine: { show: true, interval: (index) => lines.includes(index), lineStyle: line },
      },
      // On an axis of their own, bars do not make room for the others.
      ...(isCompared ? [{ ...axis, splitLine: { show: false } }] : []),
    ],
    // `BarStack` has the line at 0, over the bars. This one could be beside it by a part of a pixel.
    yAxis: valueAxis(scale, theme, 'transparent'),
    series: series.map((one) => ({
      type: 'bar',
      data: heightsOf(one, scale),
      // What has the same name lies on top of each other.
      ...(one.side && { stack: one.isPale ? 'other' : 'both' }),
      ...(one.isPale && { xAxisIndex: 1, z: 1 }),
      barMaxWidth: (isCompared && !one.isPale ? NARROW : 1) * BAR_WIDTH * theme.rem,
      // The rest is as wide as the bars.
      barCategoryGap: isCompared && !one.isPale ? `${100 - (100 - GAP) * NARROW}%` : `${GAP}%`,
      barGap: '20%',
      silent: true,
      emphasis: { disabled: true },
      itemStyle: {
        color: `${theme.color(one.color)}${one.isPale ? PALE_BAR : ''}`,
        borderRadius: roundEnd(one.side, theme),
        // Without it, the inside alone could hardly be seen.
        ...(one.isPale && { borderColor: theme.color(one.color), borderWidth: 1 }),
      },
    })),
  };
}

/** Where the bars end. One that is cut off goes to the edge, and does not end there. */
function heightsOf(series: BarSeries, scale: Scale) {
  const limit = limitOf(series, scale);
  const sign = series.side === 'down' ? -1 : 1;
  return series.values.map((value) => {
    if (value !== null && value > limit)
      return { value: sign * limit, itemStyle: { borderRadius: 0 } };
    // One without a height would still have its outline, which lies on top of the bar of the other direction.
    if (value === 0 && series.isPale) return null;
    return value && sign * value;
  });
}

/** In rem. */
const BAR_WIDTH = 1.5;
/** Between the places, in percent. */
const GAP = 36;
/** Bars in front of others, of which one has to see something on both sides. */
const NARROW = 0.5;

/** Only the end that shows the value. ECharts makes it less round where a bar is too small for that. */
function roundEnd(side: BarSeries['side'], { rem }: Theme): number[] {
  const radius = 0.25 * rem;
  return side === 'down' ? [0, 0, radius, radius] : [radius, radius, 0, 0];
}

function gridOf({ rem }: Theme, bottom: number, left = PLOT.left, top = PLOT.top) {
  return {
    left: left * rem,
    right: PLOT.right * rem,
    top: top * rem,
    bottom: bottom * rem,
    outerBoundsMode: 'none' as const,
  };
}

function textOf(theme: Theme) {
  return {
    color: theme.color('--text-muted'),
    fontFamily: theme.font,
    fontSize: theme.fontSize,
  };
}

function valueAxis(scale: Scale, theme: Theme, zero = theme.color('--border-control')) {
  return {
    type: 'value' as const,
    min: scale.min ?? 0,
    max: scale.max,
    interval: scale.interval,
    axisLine: { show: false },
    axisTick: { show: false },
    axisLabel: { ...textOf(theme), formatter: (value: number) => String(Math.abs(value)) },
    splitLine: { lineStyle: { width: 1, color: lineColors(scale, theme, zero) } },
  };
}

/** Of the lines across, from the lowest one up. Between two directions, 0 stands out. */
function lineColors({ min = 0, max, interval }: Scale, theme: Theme, zero: string): string[] {
  const count = Math.round((max - min) / interval) + 1;
  return Array.from({ length: count }, (_, index) =>
    min < 0 && index === Math.round(-min / interval) ? zero : theme.color('--border'),
  );
}

type Point = [number, number | null];

/** A value between two gaps is not a line, so it becomes a dot. Otherwise nothing would show it. */
export function toPoints(
  values: readonly (number | null)[],
  stepMinutes: number,
  meaning: Meaning = 'moment',
  offset = 0,
): (Point | { value: Point; symbol: string; symbolSize: number })[] {
  const isMissing = (index: number) => (values[index] ?? null) === null;
  const at = (index: number) => offset + index * stepMinutes;
  return values.flatMap((value, index) => {
    if (meaning === 'average') {
      const point: Point = [at(index), value];
      // The last one before a gap also goes on to the end of its time.
      const isLast = value !== null && isMissing(index + 1);
      return isLast ? [point, [at(index + 1), value] satisfies Point] : [point];
    }
    const point: Point = [at(index + PLACE[meaning]), value];
    const isAlone = value !== null && isMissing(index - 1) && isMissing(index + 1);
    return [isAlone ? { value: point, symbol: 'circle', symbolSize: 3 } : point];
  });
}

type Points = ReturnType<typeof toPoints>;

/**
 * The points within the visible part, and the next one on each side, to which the lines go on. While
 * fingers move it, each frame draws what this returns, and all of a day would take longer.
 */
export function near(points: Points, { from, to }: Span): Points {
  const at = (point: Points[number]) => (Array.isArray(point) ? point : point.value)[0];
  const first = points.findIndex((point) => at(point) >= from);
  const after = points.findIndex((point) => at(point) > to);
  if (first === -1) return points.slice(-1);
  return points.slice(Math.max(first - 1, 0), after === -1 ? undefined : after + 1);
}
