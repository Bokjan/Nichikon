import type { CSSProperties } from 'react';
import styles from './Waves.module.css';

/*
 * The light along the charge of a battery, as waves that follow each other at an even speed. The bar, the ring and the
 * cabinet each draw their own, from the beginning of the filled part on. While the battery is discharged, all of it is
 * mirrored, so that a change of the direction or the charge does not begin the movement again.
 */

/** How long a wave is, as a share of the filled part. */
export const LENGTH = 0.36;
/** How far it goes, so that it never leaves the filled part. */
export const WAY = 1 - LENGTH;
/** One of them can always be seen. */
export const WAVES = [0, 1] as const;

/** For one of them, with where it is at the end. */
export function moving(way: string) {
  return { className: styles.wave, style: { '--way': way } as CSSProperties };
}

interface GradientProps {
  id: string;
  /** From the back of a wave to its front, in units of the drawing or else as shares of the wave. */
  from: readonly [x: number, y: number];
  to: readonly [x: number, y: number];
  units?: 'userSpaceOnUse' | 'objectBoundingBox';
}

/** Brightest near its front, so that a glance is enough to see where it goes. The style sheet of the bar has the same. */
export function WaveGradient({ id, from, to, units = 'objectBoundingBox' }: GradientProps) {
  return (
    <linearGradient id={id} gradientUnits={units} x1={from[0]} y1={from[1]} x2={to[0]} y2={to[1]}>
      <stop offset="0" stopColor="#ffffff" stopOpacity="0" />
      <stop offset="0.75" stopColor="#ffffff" stopOpacity="0.55" />
      <stop offset="1" stopColor="#ffffff" stopOpacity="0" />
    </linearGradient>
  );
}
