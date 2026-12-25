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
}

interface Props {
  facts: readonly Fact[];
  /** They are not of now, although the screen is about now. */
  isStale?: boolean;
  /** Whether two of them fit beside each other. */
  canPair?: boolean;
}

/** Names with their values, one below the other, or in pairs where that would be too high. */
export function Facts({ facts, isStale, canPair }: Props) {
  return (
    <dl
      className={styles.facts}
      data-stale={isStale || undefined}
      data-pairs={canPair || undefined}
    >
      {facts.map(({ name, value, unit, place }) => {
        const Icon = place && PLACE_ICONS[place];
        return (
          <div key={name} className={styles.fact}>
            <dt style={place && ({ '--color': `var(--${place})` } as React.CSSProperties)}>
              {Icon && <Icon />}
              {name}
            </dt>
            <dd>
              {value}
              {unit && value !== NONE && (
                <span className={styles.unit}>{unit === '%' ? unit : ` ${unit}`}</span>
              )}
            </dd>
          </div>
        );
      })}
    </dl>
  );
}
