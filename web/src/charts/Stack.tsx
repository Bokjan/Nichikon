import { lazy, Suspense } from 'react';
import type { Scale, Tick } from './axis';
import { HOURS_HEIGHT, leftAt, NO_HOURS_HEIGHT, PLOT } from './geometry';
import { PLACE, type Series } from './option';
import { Probe } from './Probe';
import styles from './Stack.module.css';

const LineChart = lazy(() => import('./LineChart'));

/** Something with a name, in the colour of one of the four parties. */
export interface Key {
  readonly place: 'solar' | 'house' | 'grid' | 'battery';
  readonly name: string;
}

/** A value beside the selected time. */
export interface Row extends Key {
  readonly value: string;
}

/** One of several charts below each other. The same object as long as nothing changes in it. */
export interface Chart {
  readonly keys: readonly Key[];
  readonly unit: string;
  /** In rem, with the hours below it if it is the last one. */
  readonly height: number;
  readonly series: readonly Series[];
  readonly scale: Scale;
}

interface Props {
  charts: readonly Chart[];
  /** Minutes on the time axis, which is the same for all of them. */
  length: number;
  stepMinutes: number;
  /** Has to be the same object as long as nothing changes. */
  ticks: readonly Tick[];
  /** Without the hours, something else has to say what the ticks are. */
  hasHours?: boolean;
  hasTickLines?: boolean;
  /** The first and the last step with a value. */
  first: number;
  last: number;
  /** When a step was, and what was measured. */
  timeOf: (index: number) => string;
  rowsAt: (index: number) => readonly Row[];
  /** Where the present time is on the axis, from 0 to 1. `null` if it is somewhere else. */
  present: number | null;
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
 * The canvases are transparent. What marks a time in all of them can lie behind them, placed with
 * `leftAt` and `widthOf` like the line at the present time.
 */
export function Stack(props: Props) {
  const { charts, length, stepMinutes, ticks, hasHours = true, hasTickLines = false } = props;
  const { first, last, timeOf, rowsAt, present } = props;
  const isSpan = charts.some(({ series }) => series.some(({ meaning }) => meaning === 'average'));
  const describe = (index: number) =>
    [timeOf(index), ...rowsAt(index).map(({ name, value }) => `${name} ${value}`)].join('、');
  return (
    <Probe
      label="時刻ごとの値"
      {...{ length, stepMinutes, isSpan, first, last, describe }}
      bottom={hasHours ? HOURS_HEIGHT : NO_HOURS_HEIGHT}
      readout={(index) => <Readout time={timeOf(index)} rows={rowsAt(index)} />}
    >
      {(index) =>
        charts.map((chart, position) => {
          const isLast = position === charts.length - 1;
          const { series, scale } = chart;
          return (
            <div key={chart.keys.map(({ name }) => name).join()}>
              <Legend keys={chart.keys} unit={chart.unit} />
              <Plot
                chart={chart}
                hasHours={hasHours && isLast}
                isNamed={position === 0}
                {...{ index, length, stepMinutes, present }}
              >
                <LineChart
                  {...{ series, scale, stepMinutes, ticks, hasTickLines }}
                  hasHours={hasHours && isLast}
                />
              </Plot>
            </div>
          );
        })
      }
    </Probe>
  );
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
  hasHours: boolean;
  /** Whether the line at the present time has its name. */
  isNamed: boolean;
  index: number | null;
  length: number;
  stepMinutes: number;
  present: number | null;
  children: React.ReactNode;
}

/**
 * A chart, with a dot on each of its lines at the selected step, and a line at the present time. A
 * curve that does not reach that has stopped.
 */
function Plot({ chart, hasHours, isNamed, children, ...props }: PlotProps) {
  const { index, length, stepMinutes, present } = props;
  const { height, series, scale } = chart;
  const bottom = hasHours ? HOURS_HEIGHT : NO_HOURS_HEIGHT;
  const inner = height - PLOT.top - bottom;
  const min = scale.min ?? 0;
  return (
    <div className={styles.plot} style={{ height: `${height}rem` }}>
      <Suspense>{children}</Suspense>
      {present !== null && (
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
          if (value === null) return null;
          const part = ((index + PLACE[meaning]) * stepMinutes) / length;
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

function Readout({ time, rows }: { time: string; rows: readonly Row[] }) {
  return (
    <>
      <p className={styles.time}>{time}</p>
      <table className={styles.values}>
        <tbody>
          {rows.map(({ place, name, value }) => (
            <tr key={name}>
              <td className={styles.key} data-place={place}>
                {name}
              </td>
              <td className={styles.value}>{value}</td>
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
