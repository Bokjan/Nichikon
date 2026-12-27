import type { Key } from '../charts/parts';
import { NONE } from '../format';
import { PLACE_ICONS } from '../layout/icons';
import styles from './Facts.module.css';

export interface Fact {
  readonly name: string;
  readonly value: string;
  /** Written smaller after the value, if there is one. */
  readonly unit?: string;
  readonly place?: Key['place'];
  /** It is not of now, although the screen is about now. */
  readonly isStale?: boolean;
}

interface Props {
  facts: readonly Fact[];
  /** Whether two of them fit beside each other. */
  canPair?: boolean;
}

/** Names with their values, one below the other, or in pairs where that would be too high. */
export function Facts({ facts, canPair }: Props) {
  return (
    <dl className={styles.facts} data-pairs={canPair || undefined}>
      {facts.map(({ name, value, unit, place, isStale }) => {
        const Icon = place && PLACE_ICONS[place];
        return (
          <div key={name} className={styles.fact} data-stale={isStale || undefined}>
            <dt style={place && ({ '--color': `var(--${place})` } as React.CSSProperties)}>
              {Icon && <Icon />}
              {name}
            </dt>
            <dd>
              {value}
              {unit && value !== NONE && (
                <span className={styles.unit}>{unit.startsWith('%') ? unit : ` ${unit}`}</span>
              )}
            </dd>
          </div>
        );
      })}
    </dl>
  );
}
