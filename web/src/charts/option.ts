import type { LineSeriesOption } from 'echarts/charts';
import type { GridComponentOption } from 'echarts/components';
import type { ComposeOption } from 'echarts/core';
import type { Scale, Tick } from './axis';
import { HOURS_HEIGHT, NO_HOURS_HEIGHT, PLOT } from './geometry';
import type { Span } from './span';

export type Option = ComposeOption<GridComponentOption | LineSeriesOption>;

export interface Series {
  /** Name of the colour in tokens.css. A colour stands for the same thing everywhere. */
  readonly color: '--solar' | '--house' | '--grid' | '--battery';
  /** One for each step. `null` interrupts the line. */
  readonly values: readonly (number | null)[];
  /** Also fills the area between it and 0, lightly. */
  readonly isArea?: boolean;
  readonly meaning?: Meaning;
}

/**
 * To which part of its step a value belongs:
 *
 * - `moment`: to its start, as a single reading. This is the default.
 * - `average`: to all of it. It is drawn as a level line, so that nobody takes the way from one hour
 *   to the next for something that was measured.
 * - `end`: to its end, as the charge at the last reading.
 */
export type Meaning = 'moment' | 'average' | 'end';

/** Where in its step a value is drawn, from 0 to 1. That of an average is the middle of its line. */
export const PLACE: Record<Meaning, number> = { moment: 0, average: 0.5, end: 1 };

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
}

/** What a chart takes from the style sheets. A canvas does not follow them by itself. */
export interface Theme {
  readonly color: (name: string) => string;
  readonly font: string;
  readonly fontSize: number;
  /** Pixels in a rem. */
  readonly rem: number;
}

/** Describes lines over some time for ECharts. */
export function lineOption(
  { series, stepMinutes, offset = 0, view, ticks, scale, hasHours, hasTickLines = false }: Lines,
  theme: Theme,
): Option {
  const text = {
    color: theme.color('--text-muted'),
    fontFamily: theme.font,
    fontSize: theme.fontSize,
  };
  const line = { color: theme.color('--border'), width: 1 };
  const min = scale.min ?? 0;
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
    grid: {
      left: PLOT.left * theme.rem,
      right: PLOT.right * theme.rem,
      top: PLOT.top * theme.rem,
      bottom: (hasHours ? HOURS_HEIGHT : NO_HOURS_HEIGHT) * theme.rem,
      outerBoundsMode: 'none',
    },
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
    yAxis: {
      type: 'value',
      min,
      max: scale.max,
      interval: scale.interval,
      axisLine: { show: false },
      axisTick: { show: false },
      axisLabel: { ...text, formatter: (value: number) => String(Math.abs(value)) },
      splitLine: { lineStyle: { ...line, color: lineColors(scale, theme) } },
    },
    series: series.map(({ color, values, isArea, meaning = 'moment' }) => ({
      type: 'line',
      data: near(toPoints(values, stepMinutes, meaning, offset), view),
      ...(meaning === 'average' && { step: 'end' }),
      symbol: 'none',
      silent: true,
      emphasis: { disabled: true },
      lineStyle: { color: theme.color(color), width: 2, join: 'round', cap: 'round' },
      itemStyle: { color: theme.color(color) },
      ...(isArea && { areaStyle: { color: theme.color(color), opacity: 0.15 } }),
    })),
  };
}

/** Of the lines across, from the lowest one up. Between two directions, 0 stands out. */
function lineColors({ min = 0, max, interval }: Scale, theme: Theme): string[] {
  const count = Math.round((max - min) / interval) + 1;
  return Array.from({ length: count }, (_, index) =>
    theme.color(min < 0 && index === Math.round(-min / interval) ? '--border-control' : '--border'),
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
