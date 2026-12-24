import type { Key } from '../charts/parts';
import { formatEnergy, formatPercent, withUnit } from '../format';
import styles from './Amounts.module.css';

export interface Amount extends Key {
  /** In Wh. */
  readonly value: number | null;
}

interface Props {
  /** For the heading, unique on the screen. */
  id: string;
  title: string;
  /** Beside the title: for which time they are. */
  time: string | null;
  /** A short mark beside the title. */
  badge?: string | null;
  /** In percent. */
  shares: readonly { name: string; value: number | null }[];
  amounts: readonly Amount[];
  /** They are not of now, although the screen is about now. */
  isStale: boolean;
  /** Something about them has to be known to read them right. */
  notes: readonly string[];
  /** Why there are none. */
  failure: string | null;
  /** They are written somewhere else, and only what has to be known about them is here. */
  isElsewhere?: boolean;
}

/** The energy of some time, and what follows from it. */
export function Amounts(props: Props) {
  const { id, title, time, badge, shares, amounts, isStale, notes, failure } = props;
  const { isElsewhere = false } = props;
  // From 1000 kWh on, as in a year, two of them do not fit beside each other everywhere.
  const isLong = amounts.some(({ value }) => formatEnergy(value).length > 5);
  /** Then, a title would stand there alone. Who jumps from one to the next still finds it. */
  const isEmpty = isElsewhere && time === null && !badge && failure === null && notes.length === 0;
  return (
    <section
      aria-labelledby={id}
      className={isEmpty ? styles.hidden : styles.totals}
      data-stale={isStale || undefined}
    >
      <div className={styles.head}>
        <h2 id={id} className={styles.title}>
          {title}
          {notes.length > 0 && <span aria-hidden="true">＊</span>}
        </h2>
        {time !== null && <p className={styles.asOf}>{time}</p>}
        {badge && <p className={styles.badge}>{badge}</p>}
        {!isElsewhere && (
          <div className={styles.shares}>
            {shares.map(({ name, value }) => (
              <p key={name} className={styles.share}>
                {name} <span className={styles.number}>{withUnit(formatPercent(value), '%')}</span>
              </p>
            ))}
          </div>
        )}
      </div>
      {!isElsewhere && (
        <dl className={styles.tiles} data-count={amounts.length} data-long={isLong || undefined}>
          {amounts.map(({ place, name, value }) => (
            <div key={name} className={styles.tile} data-place={place}>
              <dt>{name}</dt>
              <dd>
                <span className={styles.number}>{formatEnergy(value)}</span>
                {value !== null && <span className={styles.unit}> kWh</span>}
              </dd>
            </div>
          ))}
        </dl>
      )}
      {failure !== null && <p className={styles.note}>{failure}</p>}
      {notes.map((note) => (
        <p key={note} className={styles.note}>
          <span aria-hidden="true">＊</span>
          {note}
        </p>
      ))}
    </section>
  );
}
