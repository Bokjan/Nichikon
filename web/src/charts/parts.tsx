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
  /** The same of another period. */
  readonly other?: string | undefined;
}

/** What lines or bars of another period stand for: 「前月」. */
export interface PaleKey {
  readonly place: Key['place'];
  readonly name: string;
}

/** Height of a legend in rem. */
const LEGEND_HEIGHT = 1.5;

/** Height of a stack in rem, for what takes its place. */
export function stackHeight(heights: readonly number[]): number {
  return heights.reduce((sum, height) => sum + LEGEND_HEIGHT + height, 0);
}

/** A row for screen readers. */
export function inWords({ name, value, most, other }: Row, compared?: string): string {
  const also = [most, other !== undefined && `${compared} ${other}`].filter(Boolean).join('、');
  return `${name} ${value}${also ? `（${also}）` : ''}`;
}

interface LegendProps {
  keys: readonly Key[];
  unit: string;
  /** Whether they stand for bars, and not for lines. */
  isOfBars?: boolean;
  /** Something of another period, to compare with. */
  pale?: PaleKey | undefined;
}

export function Legend({ keys, unit, isOfBars, pale }: LegendProps) {
  return (
    <p className={styles.legend} style={{ height: `${LEGEND_HEIGHT}rem` }} aria-hidden="true">
      {keys.map(({ place, name }) => (
        <span key={name} className={styles.key} data-place={place} data-bar={isOfBars}>
          {name}
        </span>
      ))}
      {pale && (
        <span className={styles.key} data-place={pale.place} data-bar={isOfBars} data-pale>
          {pale.name}
        </span>
      )}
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
  /** When the values of another period were, that are beside them. */
  otherTime?: string | undefined;
}

/** The values at the selected place, to look at. */
export function Readout({ time, rows, isOfBars, otherTime }: ReadoutProps) {
  return (
    <>
      <p className={styles.time}>{time}</p>
      {otherTime !== undefined && <p className={styles.other}>{otherTime}</p>}
      <table className={styles.values}>
        <tbody>
          {rows.map(({ place, name, value, most, other }) => (
            <tr key={name}>
              <td className={styles.key} data-place={place} data-bar={isOfBars}>
                {name}
              </td>
              <td className={styles.value}>{value}</td>
              {other !== undefined && <td className={styles.other}>{other}</td>}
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
