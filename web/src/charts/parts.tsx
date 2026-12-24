import { leftAt, PLOT } from './geometry';
import styles from './parts.module.css';

/** What charts below each other have in common, whether they consist of lines or of bars. */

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

/** Height of a legend in rem. */
const LEGEND_HEIGHT = 1.5;

/** Height of a stack in rem, for what takes its place. */
export function stackHeight(heights: readonly number[]): number {
  return heights.reduce((sum, height) => sum + LEGEND_HEIGHT + height, 0);
}

/** A row for screen readers. */
export function inWords({ name, value, most }: Row): string {
  return `${name} ${value}${most ? `（${most}）` : ''}`;
}

interface LegendProps {
  keys: readonly Key[];
  unit: string;
  /** Whether they stand for bars, and not for lines. */
  isOfBars?: boolean;
}

export function Legend({ keys, unit, isOfBars }: LegendProps) {
  return (
    <p className={styles.legend} style={{ height: `${LEGEND_HEIGHT}rem` }} aria-hidden="true">
      {keys.map(({ place, name }) => (
        <span key={name} className={styles.key} data-place={place} data-bar={isOfBars}>
          {name}
        </span>
      ))}
      <span className={styles.unit}>（{unit}）</span>
    </p>
  );
}

interface PresentProps {
  /** Where it is, from 0 to 1. Outside of that, there is no line. */
  present: number;
  /** Room below the plot, in rem. */
  bottom: number;
  /** And above it. */
  top?: number;
  left?: number;
  isNamed: boolean;
}

/** A line at the present time. A curve that does not reach it has stopped. */
export function PresentLine(props: PresentProps) {
  const { present, bottom, top = PLOT.top, left = PLOT.left, isNamed } = props;
  if (!isWithin(present)) return null;
  return (
    <span
      className={styles.now}
      style={{ left: leftAt(present, left), top: `${top}rem`, bottom: `${bottom}rem` }}
      aria-hidden="true"
    >
      {isNamed && '今'}
    </span>
  );
}

/** Whether a place is visible. */
export const isWithin = (part: number) => part >= 0 && part <= 1;

interface ReadoutProps {
  time: string;
  rows: readonly Row[];
  isOfBars?: boolean;
}

/** The values at the selected place, to look at. */
export function Readout({ time, rows, isOfBars }: ReadoutProps) {
  return (
    <>
      <p className={styles.time}>{time}</p>
      <table className={styles.values}>
        <tbody>
          {rows.map(({ place, name, value, most }) => (
            <tr key={name}>
              <td className={styles.key} data-place={place} data-bar={isOfBars}>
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
