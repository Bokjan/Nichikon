import { lazy, Suspense, useMemo, useState } from 'react';
import type { Scale, Tick } from './axis';
import { HOURS_HEIGHT, leftAt, NO_HOURS_HEIGHT, PLOT } from './geometry';
import { PLACE, type Series } from './option';
import { Probe } from './Probe';
import styles from './Stack.module.css';
import { partOf, type Span } from './span';
import type { Zoom } from './useZoom';

const LineChart = lazy(() => import('./LineChart'));

/** Something with a name, in the colour of one of the four parties. */
export interface Key {
  readonly place: 'solar' | 'house' | 'grid' | 'battery';
  readonly name: string;
}

/** A value beside the selected time. */
export interface Row extends Key {
  readonly value: string;
  /** How high it was within the step, if that is worth mentioning. */
  readonly most?: string | undefined;
}

/** One of several charts below each other. The same object as long as nothing changes in it. */
export interface Chart {
  readonly keys: readonly Key[];
  readonly unit: string;
  /** In rem, with the hours below it if it is the last one. */
  readonly height: number;
  readonly series: readonly Series[];
  /** The scale that fits the steps from the first one up to the second one, which is not one of them. */
  readonly scaleOf: (from: number, to: number) => Scale;
}

interface Props {
  charts: readonly Chart[];
  /** Minutes on the time axis, which is the same for all of them. */
  length: number;
  zoom: Zoom;
  stepMinutes: number;
  /** When the first step begins, in minutes since the start of the axis, if that is another one. */
  offset?: number;
  /** Those of the visible part. Has to be the same object as long as nothing changes. */
  ticks: readonly Tick[];
  hasTickLines?: boolean;
  /** When the first and the last step with a value begin, in minutes since the start of the axis. */
  first: number;
  last: number;
  /** When a step was, and what was measured. */
  timeOf: (index: number) => string;
  rowsAt: (index: number) => readonly Row[];
  /** A part of the axis in words. */
  spanText: (span: Span) => string;
  /** The present time, in minutes since the start of the axis. It may be outside of it. */
  present: number;
}

/** Height of a legend in rem. */
const LEGEND_HEIGHT = 1.5;

/** Height of a stack in rem, for what takes its place. */
export function stackHeight(heights: readonly number[]): number {
  return heights.reduce((sum, height) => sum + LEGEND_HEIGHT + height, 0);
}

/**
 * Charts with the same time axis below each other, and one position at which the values of all of them
 * can be read. Two quantities with different units never share a chart.
 *
 * The user can zoom into all of them at once. The scales then fit what is visible, but only when it
 * rests: while a finger moves the charts, the lines would go up and down as well.
 *
 * The canvases are transparent. What marks a time in all of them can lie behind them, placed with
 * `partOf`, `leftAt` and `widthOf` like the line at the present time.
 */
export function Stack(props: Props) {
  const { charts, length, zoom, stepMinutes, offset = 0, ticks, hasTickLines = false } = props;
  const { first, last, timeOf, rowsAt, spanText, present } = props;
  const isSpan = charts.some(({ series }) => series.some(({ meaning }) => meaning === 'average'));
  const whole = useMemo(() => ({ from: 0, to: length }), [length]);
  const view = zoom.span ?? whole;
  const settled = zoom.settled ?? whole;
  const fitting = useMemo(() => {
    const [from, to] = [settled.from, settled.to].map((at) => (at - offset) / stepMinutes);
    return charts.map(({ scaleOf }) =>
      // A line also goes on to the next reading, which is outside. An average ends with its step.
      scaleOf(Math.max(Math.floor(from ?? 0), 0), Math.ceil(to ?? 0) + (isSpan ? 0 : 1)),
    );
  }, [charts, settled, offset, stepMinutes, isSpan]);
  const scales = useHeld(fitting, zoom.isMoving);
  const describe = (index: number) => [timeOf(index), ...rowsAt(index).map(inWords)].join('、');
  return (
    <Probe
      label="時刻ごとの値"
      {...{ length, view, zoom, stepMinutes, offset, isSpan, first, last, describe, spanText }}
      bottom={HOURS_HEIGHT}
      readout={(index) => <Readout time={timeOf(index)} rows={rowsAt(index)} />}
    >
      {(index) =>
        charts.map((chart, position) => {
          const hasHours = position === charts.length - 1;
          const { series } = chart;
          const scale = scales[position] ?? NO_SCALE;
          const at = (part: number) =>
            index === null ? null : partOf(view, offset + (index + part) * stepMinutes);
          return (
            <div key={chart.keys.map(({ name }) => name).join()}>
              <Legend keys={chart.keys} unit={chart.unit} />
              <Plot
                {...{ chart, scale, index, hasHours, at }}
                isNamed={position === 0}
                present={partOf(view, present)}
              >
                <LineChart
                  {...{ series, scale, stepMinutes, offset, view, ticks, hasTickLines, hasHours }}
                />
              </Plot>
            </div>
          );
        })
      }
    </Probe>
  );
}

function inWords({ name, value, most }: Row): string {
  return `${name} ${value}${most ? `（${most}）` : ''}`;
}

const NO_SCALE: Scale = { max: 1, interval: 1 };

/** The value, or the one from before for as long as that is held. */
function useHeld<T>(value: T, isHeld: boolean): T {
  const [held, setHeld] = useState(value);
  if (isHeld) return held;
  if (held !== value) setHeld(value);
  return value;
}

function Legend({ keys, unit }: { keys: readonly Key[]; unit: string }) {
  return (
    <p className={styles.legend} style={{ height: `${LEGEND_HEIGHT}rem` }} aria-hidden="true">
      {keys.map(({ place, name }) => (
        <span key={name} className={styles.key} data-place={place}>
          {name}
        </span>
      ))}
      <span className={styles.unit}>（{unit}）</span>
    </p>
  );
}

interface PlotProps {
  chart: Chart;
  scale: Scale;
  hasHours: boolean;
  /** Whether the line at the present time has its name. */
  isNamed: boolean;
  index: number | null;
  /** Where a part of the selected step is in the plot, from 0 to 1. */
  at: (part: number) => number | null;
  present: number;
  children: React.ReactNode;
}

/**
 * A chart, with a dot on each of its lines at the selected step, and a line at the present time. A
 * curve that does not reach that has stopped.
 */
function Plot({ chart, scale, hasHours, isNamed, index, at, present, children }: PlotProps) {
  const { height, series } = chart;
  const bottom = hasHours ? HOURS_HEIGHT : NO_HOURS_HEIGHT;
  const inner = height - PLOT.top - bottom;
  const min = scale.min ?? 0;
  return (
    <div className={styles.plot} style={{ height: `${height}rem` }}>
      <Suspense>{children}</Suspense>
      {isWithin(present) && (
        <span
          className={styles.now}
          style={{ left: leftAt(present), top: `${PLOT.top}rem`, bottom: `${bottom}rem` }}
          aria-hidden="true"
        >
          {isNamed && '今'}
        </span>
      )}
      {index !== null &&
        series.map(({ color, values, meaning = 'moment' }) => {
          const value = values[index] ?? null;
          const part = at(PLACE[meaning]);
          // That of an average can be before or after what is visible, although some of its line is not.
          if (value === null || part === null || !isWithin(part)) return null;
          return (
            <span
              key={color}
              className={styles.dot}
              style={{
                left: leftAt(part),
                top: `${PLOT.top + inner * (1 - (value - min) / (scale.max - min))}rem`,
                background: `var(${color})`,
              }}
            />
          );
        })}
    </div>
  );
}

const isWithin = (part: number) => part >= 0 && part <= 1;

function Readout({ time, rows }: { time: string; rows: readonly Row[] }) {
  return (
    <>
      <p className={styles.time}>{time}</p>
      <table className={styles.values}>
        <tbody>
          {rows.map(({ place, name, value, most }) => (
            <tr key={name}>
              <td className={styles.key} data-place={place}>
                {name}
              </td>
              <td className={styles.value}>{value}</td>
              {most && <td className={styles.most}>{most}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

/** In place of charts, and as high as they are, so that nothing moves when they come. */
export function NoCharts({ text, height }: { text: string; height: number }) {
  return (
    <div className={styles.empty} style={{ height: `${height}rem` }}>
      <p>{text}</p>
    </div>
  );
}
