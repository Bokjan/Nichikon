import { useId } from 'react';
import type { Key } from '../charts/parts';
import type { Direction } from '../energy/streams';
import styles from './Ring.module.css';
import { LENGTH, moving, WAVES, WAY, WaveGradient } from './Waves';

interface Props {
  /** How much of it is filled, from 0 to 1. `null` if that is not known. */
  part: number | null;
  place: Key['place'];
  /** In percent of its diameter. */
  width: number;
  /** Without its colour, because it is not of now. */
  isStale: boolean;
  /** For a battery: light flows along the part, onwards while it is charged and back while it is discharged. */
  change?: Direction;
}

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
      {part !== null && part > 0 && change !== 'none' && !isStale && (
        <Light part={part} change={change} circle={circle} />
      )}
    </svg>
  );
}

interface LightProps {
  part: number;
  change: Direction;
  circle: { cx: number; cy: number; r: number; strokeWidth: number };
}

/** The waves on the part. They are drawn from the right on, where a circle begins, and turned to the top. */
function Light({ part, change, circle }: LightProps) {
  const id = useId();
  const angle = part * 360;
  const length = LENGTH * angle * (Math.PI / 180);
  const isBack = change === 'to_house';
  return (
    <g
      data-change={change}
      transform={
        isBack ? `rotate(${angle - 90} 50 50) matrix(1 0 0 -1 0 100)` : 'rotate(-90 50 50)'
      }
    >
      {/* A straight one is enough, since a wave is never as long as half of the ring. */}
      <WaveGradient
        id={id}
        units="userSpaceOnUse"
        from={[50 + circle.r, 50]}
        to={[50 + circle.r * Math.cos(length), 50 + circle.r * Math.sin(length)]}
      />
      {WAVES.map((wave) => {
        const { className, style } = moving(`rotate(${WAY * angle}deg)`);
        return (
          <circle
            key={wave}
            className={`${styles.light} ${className}`}
            style={style}
            {...circle}
            stroke={`url(#${id})`}
            pathLength="100"
            strokeDasharray={`${LENGTH * part * 100} 100`}
          />
        );
      })}
    </g>
  );
}
