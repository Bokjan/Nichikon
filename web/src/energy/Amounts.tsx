import type { ReactNode } from 'react';
import type { Key } from '../charts/parts';
import { formatEnergy, NONE, withUnit } from '../format';
import { PLACE_ICONS } from '../layout/icons';
import { Badge } from '../ui/Badge';
import { Notes } from '../ui/Notes';
import ui from '../ui/ui.module.css';
import styles from './Amounts.module.css';
import { type Part, piecesOf } from './split';

export interface Amount extends Key {
  /** In Wh. */
  readonly value: number | null;
  /** How it differs from another time, to look at and for screen readers. */
  readonly than?: { readonly text: string; readonly words: string } | undefined;
}

interface Props {
  /** For the heading, unique on the screen. */
  id: string;
  title: string;
  /** Beside the title: for which time they are. */
  time: string | null;
  /** A short mark beside the title. */
  badge?: string | null;
  shares: readonly { name: string; part: Part | null }[];
  amounts: readonly Amount[];
  /** They are not of now, although the screen is about now. */
  isStale: boolean;
  /** Something about them has to be known to read them right. */
  notes: readonly string[];
  /** Why there are none. */
  failure: string | null;
  /** They are written somewhere else, and only what has to be known about them is here. */
  isElsewhere?: boolean;
  /** Whether they are to be read from further away. */
  isLarge?: boolean;
  /** Below everything else. */
  children?: ReactNode;
}

/** The energy of some time, and what follows from it. */
export function Amounts(props: Props) {
  const { id, title, time, badge, shares, amounts, isStale, notes, failure } = props;
  const { isElsewhere = false, isLarge = false, children } = props;
  /** Then, a title would stand there alone. Who jumps from one to the next still finds it. */
  const isEmpty = isElsewhere && time === null && !badge && failure === null && notes.length === 0;
  return (
    <section
      aria-labelledby={id}
      className={isEmpty ? ui.hidden : styles.totals}
      data-stale={isStale || undefined}
      data-large={isLarge || undefined}
    >
      <div className={ui.head}>
        <h2 id={id} className={ui.title}>
          {title}
          {notes.length > 0 && <span aria-hidden="true">＊</span>}
        </h2>
        {time !== null && <p className={ui.remark}>{time}</p>}
        {badge && <Badge>{badge}</Badge>}
        {!isElsewhere && shares.length > 0 && (
          <div className={styles.shares} data-count={shares.length}>
            {shares.map(({ name, part }) => {
              const { number, limit } = piecesOf(part?.share ?? NONE);
              return (
                <p key={name} className={styles.share}>
                  {name}{' '}
                  <span className={styles.number}>
                    {withUnit(number, '%')}
                    {limit && <span className={styles.limit}>{limit}</span>}
                  </span>
                </p>
              );
            })}
          </div>
        )}
      </div>
      {!isElsewhere && (
        <dl className={styles.tiles} data-count={amounts.length}>
          {amounts.map(({ place, name, value, than }) => {
            const Icon = PLACE_ICONS[place];
            return (
              <div key={name} className={styles.tile} data-place={place}>
                <dt>
                  <Icon />
                  {name}
                </dt>
                <dd>
                  <span className={styles.number}>{formatEnergy(value)}</span>
                  {value !== null && <span className={styles.unit}> kWh</span>}
                </dd>
                {than && (
                  <dd className={styles.than}>
                    <span className={ui.hidden}>{than.words}</span>
                    <span aria-hidden="true">{than.text}</span>
                  </dd>
                )}
              </div>
            );
          })}
        </dl>
      )}
      {failure !== null && <p className={`${ui.remark} ${styles.failure}`}>{failure}</p>}
      <Notes notes={notes} sign="＊" summary="実際の量と異なることがあります" counted="理由" />
      {children}
    </section>
  );
}
