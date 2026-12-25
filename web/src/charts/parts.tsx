import { NONE, withUnit } from '../format';
import ui from '../ui/ui.module.css';
import type { Side } from './axis';
import { leftAt, PLOT } from './geometry';
import styles from './parts.module.css';
import { type KeyId, PALE } from './switches';

/** What charts below each other have in common, whether they consist of lines or of bars. */

/**
 * Something with a name, in the colour of one of the four parties, or in that of what was sold or discharged.
 * What was bought has the colour of the grid, and what was charged that of the battery.
 */
export interface Key {
  readonly place: 'solar' | 'house' | 'grid' | 'sold' | 'battery' | 'discharged';
  readonly name: string;
  /** Where it is in a chart that goes both ways. */
  readonly side?: Side;
}

/** A value beside the selected time. */
export interface Row extends Key {
  readonly value: string;
  /** How high it was within the step, in kW, if that is worth mentioning. */
  readonly most?: string | undefined;
  /** The same in another unit, in place of `most`. */
  readonly also?: string | undefined;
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

const mostText = (most: string) => `最大${most}`;

/** What is between the name and the value. */
const besideOf = ({ most, also }: Row) => (most ? mostText(most) : also);

/** A row for screen readers. */
export function inWords({ name, value, most, also, other }: Row, compared?: string): string {
  const beside = [
    most && mostText(withUnit(most, 'kW')),
    also,
    other !== undefined && `${compared} ${other}`,
  ]
    .filter(Boolean)
    .join('、');
  return `${name} ${value}${beside ? `（${beside}）` : ''}`;
}

interface LegendProps {
  keys: readonly Key[];
  unit: string;
  /** Whether they stand for bars, and not for lines. */
  isOfBars?: boolean;
  /** Something of another period, to compare with. */
  pale?: PaleKey | undefined;
  /** Those that are switched off. */
  off?: readonly KeyId[];
  /** Switches one off or on. Without it, they are only to look at. */
  press?: ((id: KeyId) => void) | undefined;
}

/**
 * What the lines or bars of a chart stand for. If there are several, each is a button that hides or shows its own.
 * They lie above the `Surface`, beside which they are in the page: a slider cannot have buttons in it.
 */
export function Legend({ keys, unit, isOfBars, pale, off = [], press }: LegendProps) {
  const all = [
    ...keys.map(({ place, name }) => ({ id: place as KeyId, place, name, isPale: undefined })),
    ...(pale ? [{ id: PALE as KeyId, ...pale, isPale: true }] : []),
  ];
  const style = { height: `${LEGEND_HEIGHT}rem` };
  const inUnit = (
    <span className={styles.unit} aria-hidden="true">
      （{unit}）
    </span>
  );
  if (!press || all.length === 1) {
    return (
      <p className={styles.legend} style={style} aria-hidden="true">
        {all.map(({ id, place, name, isPale }) => (
          <span
            key={id}
            className={styles.key}
            data-place={place}
            data-bar={isOfBars}
            data-pale={isPale}
          >
            <KeyName name={name} />
          </span>
        ))}
        {inUnit}
      </p>
    );
  }
  return (
    <fieldset className={styles.legend} style={style}>
      <legend className={ui.hidden}>グラフに表示する項目</legend>
      {all.map(({ id, place, name, isPale }) => {
        const isOn = !off.includes(id);
        return (
          <button
            key={id}
            type="button"
            className={styles.key}
            data-place={place}
            data-bar={isOfBars}
            data-pale={isPale}
            aria-label={`${name}を表示`}
            aria-pressed={isOn}
            // An empty chart would tell nothing.
            aria-disabled={(isOn && off.length === all.length - 1) || undefined}
            onClick={() => press(id)}
          >
            <KeyName name={name} />
          </button>
        );
      })}
      {inUnit}
    </fieldset>
  );
}

/** Without the date of another period where there is little room. That is above the charts as well. */
const KeyName = ({ name }: { name: string }) => {
  const [short, ...date] = name.split(/(?=（)/);
  return (
    <span>
      {short}
      {date.length > 0 && <span className={styles.when}>{date}</span>}
    </span>
  );
};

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

/** The values at a place. */
export interface Reading {
  readonly time: string;
  readonly rows: readonly Row[];
  /** When the values of another period were, that are beside them. */
  readonly otherTime?: string | undefined;
}

const COLUMNS = ['name', 'beside', 'value', 'other'] as const;

/** What has to fit beside a chart at any of its places: the texts above the values, and those of each column. */
export interface Room {
  readonly times: readonly string[];
  readonly otherTimes: readonly string[];
  readonly columns: Readonly<Record<(typeof COLUMNS)[number], readonly string[]>>;
}

/**
 * The room for all readings of a chart. With it, they are all as wide as the widest one, and nothing jumps while
 * somebody moves over the chart.
 *
 * All digits are equally wide, and so are the names of the weekdays. So only a few different texts are left, and
 * the browser finds the widest of them.
 */
export function roomFor(readings: readonly Reading[]): Room {
  const texts = (of: (reading: Reading) => readonly (string | undefined)[]) => [
    ...new Set(readings.flatMap(of).flatMap((text) => (text ? [shapeOf(text)] : []))),
  ];
  const column = (of: (row: Row) => string | undefined) => texts(({ rows }) => rows.map(of));
  return {
    times: texts(({ time }) => [time]),
    otherTimes: texts(({ otherTime }) => [otherTime]),
    columns: {
      name: column(({ name }) => name),
      beside: column(besideOf),
      value: column(({ value }) => value),
      other: column(({ other }) => other),
    },
  };
}

const shapeOf = (text: string) =>
  text.replace(/\d/g, '0').replace(/（[月火水木金土日]）/g, '（日）');

/** Takes the width of the widest of some texts, and no height. */
export function RoomFor({ texts }: { texts: readonly string[] }) {
  return texts.map((text) => <div key={text} className={styles.room} data-text={text} />);
}

interface ReadoutProps extends Reading {
  room: Room;
  isOfBars?: boolean;
}

/** The values at the selected place, to look at. */
export function Readout({ time, rows, otherTime, room, isOfBars }: ReadoutProps) {
  const { columns } = room;
  const isCompared = columns.other.length > 0;
  const longest = Math.max(...COLUMNS.map((column) => columns[column].length));
  return (
    <>
      <RoomFor texts={[...room.times, ...room.otherTimes]} />
      <p className={styles.time}>{time}</p>
      {/* The line stays, so that the values do not go up where there is nothing to compare with. */}
      {room.otherTimes.length > 0 && <p className={styles.other}>{otherTime ?? '\u00a0'}</p>}
      <table className={styles.values}>
        <tbody>
          {rows.map((row) => (
            <tr key={row.name}>
              <td className={styles.key} data-place={row.place} data-bar={isOfBars}>
                {row.name}
              </td>
              <td className={styles.beside}>{besideOf(row)}</td>
              <td className={styles.value}>{row.value}</td>
              {isCompared && <td className={styles.other}>{row.other ?? NONE}</td>}
            </tr>
          ))}
        </tbody>
        <tbody>
          {Array.from({ length: longest }, (_, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: that is what they are
            <tr key={index}>
              <Reserved className={styles.key} text={columns.name[index]} />
              <Reserved className={styles.beside} text={columns.beside[index]} />
              <Reserved className={styles.value} text={columns.value[index]} />
              {isCompared && <Reserved className={styles.other} text={columns.other[index]} />}
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

function Reserved({
  className,
  text,
}: {
  className: string | undefined;
  text?: string | undefined;
}) {
  return <td className={`${className} ${styles.room}`} data-text={text} />;
}

/** What is to be known about a place, below its values. It never makes them wider. */
export function Remarks({ texts }: { texts: readonly string[] }) {
  if (texts.length === 0) return null;
  return (
    <div className={styles.remarks}>
      {texts.map((text) => (
        <p key={text}>{text}</p>
      ))}
    </div>
  );
}

interface NoChartsProps {
  text: string;
  /** In rem. If they fill what they are in, the least. */
  height: number;
  isFilling?: boolean | undefined;
}

/** In place of charts, and as high as they are, so that nothing moves when they come. */
export function NoCharts({ text, height, isFilling }: NoChartsProps) {
  return (
    <div
      className={styles.empty}
      style={
        isFilling ? { flex: '1 0 auto', minHeight: `${height}rem` } : { height: `${height}rem` }
      }
    >
      <p>{text}</p>
    </div>
  );
}
