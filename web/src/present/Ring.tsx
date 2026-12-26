import type { CSSProperties } from 'react';
import type { Key } from '../charts/parts';
import type { Direction } from '../energy/streams';
import styles from './Ring.module.css';

interface Props {
  /** How much of it is filled, from 0 to 1. `null` if that is not known. */
  part: number | null;
  place: Key['place'];
  /** In percent of its diameter. */
  width: number;
  /** Without its colour, because it is not of now. */
  isStale: boolean;
  /** For a battery: a light goes along the part, onwards while it is charged and back while it is discharged. */
  change?: Direction;
}

/** How long the light is, in percent of the ring. */
const LIGHT = 7;

/** A share as a part of a ring, from the top on. What it says is also written in words. */
export function Ring({ part, place, width, isStale, change = 'none' }: Props) {
  const circle = { cx: 50, cy: 50, r: 50 - width / 2, strokeWidth: width };
  return (
    <svg
      className={styles.ring}
      viewBox="0 0 100 100"
      data-stale={isStale || undefined}
      aria-hidden="true"
    >
      <circle className={styles.track} {...circle} />
      {/* Of nothing, the round ends would still be there. */}
      {part !== null && part > 0 && (
        <circle
          className={styles.part}
          style={{ stroke: isStale ? undefined : `var(--${place})` }}
          {...circle}
          pathLength="100"
          strokeDasharray={`${part * 100} 100`}
          transform="rotate(-90 50 50)"
        />
      )}
      {part !== null && part * 100 > LIGHT && change !== 'none' && !isStale && (
        <circle
          className={styles.light}
          data-change={change}
          style={{ '--way': `${Math.round((part * 100 - LIGHT) * 3.6)}deg` } as CSSProperties}
          {...circle}
          pathLength="100"
          strokeDasharray={`${LIGHT} 100`}
        />
      )}
    </svg>
  );
}
