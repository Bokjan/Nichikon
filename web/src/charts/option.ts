import type { LineSeriesOption } from 'echarts/charts';
import type { GridComponentOption } from 'echarts/components';
import type { ComposeOption } from 'echarts/core';
import type { Scale, Tick } from './axis';
import { HOURS_HEIGHT, NO_HOURS_HEIGHT, PLOT } from './geometry';

export type Option = ComposeOption<GridComponentOption | LineSeriesOption>;

export interface Series {
  /** Name of the colour in tokens.css. A colour stands for the same thing everywhere. */
  readonly color: '--solar' | '--house' | '--grid' | '--battery';
  /** One for each step. `null` interrupts the line. */
  readonly values: readonly (number | null)[];
  /** Also fills the area below it, lightly. */
  readonly isArea?: boolean;
}

export interface Lines {
  readonly series: readonly Series[];
  readonly stepMinutes: number;
  readonly ticks: readonly Tick[];
  readonly scale: Scale;
  /** Whether the hours are written below it. In a stack, only the last chart has them. */
  readonly hasHours: boolean;
}

/** What a chart takes from the style sheets. A canvas does not follow them by itself. */
export interface Theme {
  readonly color: (name: string) => string;
  readonly font: string;
  readonly fontSize: number;
  /** Pixels in a rem. */
  readonly rem: number;
}

/** Describes lines over a day for ECharts. */
export function lineOption(
  { series, stepMinutes, ticks, scale, hasHours }: Lines,
  theme: Theme,
): Option {
  const text = {
    color: theme.color('--text-muted'),
    fontFamily: theme.font,
    fontSize: theme.fontSize,
  };
  const line = { color: theme.color('--border'), width: 1 };
  const at = ticks.map((tick) => tick.at);
  const labels = new Map(ticks.map(({ at, label }) => [at, label]));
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
      min: 0,
      max: at.at(-1) ?? 0,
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
      splitLine: { show: false },
    },
    yAxis: {
      type: 'value',
      min: 0,
      max: scale.max,
      interval: scale.interval,
      axisLine: { show: false },
      axisTick: { show: false },
      axisLabel: text,
      splitLine: { lineStyle: line },
    },
    series: series.map(({ color, values, isArea }) => ({
      type: 'line',
      data: toPoints(values, stepMinutes),
      symbol: 'none',
      silent: true,
      emphasis: { disabled: true },
      lineStyle: { color: theme.color(color), width: 2, join: 'round', cap: 'round' },
      itemStyle: { color: theme.color(color) },
      ...(isArea && { areaStyle: { color: theme.color(color), opacity: 0.15 } }),
    })),
  };
}

type Point = [number, number | null];

/** A value between two gaps is not a line, so it becomes a dot. Otherwise nothing would show it. */
export function toPoints(
  values: readonly (number | null)[],
  stepMinutes: number,
): (Point | { value: Point; symbol: string; symbolSize: number })[] {
  const isMissing = (index: number) => (values[index] ?? null) === null;
  return values.map((value, index) => {
    const point: Point = [index * stepMinutes, value];
    const isAlone = value !== null && isMissing(index - 1) && isMissing(index + 1);
    return isAlone ? { value: point, symbol: 'circle', symbolSize: 3 } : point;
  });
}
