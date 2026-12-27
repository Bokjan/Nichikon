import type { CSSProperties } from 'react';
import { raysThrough } from './light';
import { lightOf, type Places, type Point, round, round3 } from './places';
import styles from './Scene.module.css';

/**
 * From where at the sun, in its radii to the side, to where on the roof, in halves of what the light falls on, and how
 * wide in the same and how bright each of them is. A wide one, and three narrow ones that are a little clearer.
 */
const RAYS = [
  { from: 0, to: 0, width: 1.05, reach: 1.08, full: 0.8, light: 'wide' },
  { from: -1.3, to: -0.55, width: 0.26, reach: 1.04, full: 0.45, light: 'narrow' },
  { from: 0.1, to: 0.02, width: 0.22, reach: 1.04, full: 0.5, light: 'narrow' },
  { from: 1.4, to: 0.6, width: 0.3, reach: 1.04, full: 0.45, light: 'narrow' },
] as const;

interface Props {
  id: string;
  places: Places;
  sun: Point;
  /** From 0 to 1. None if the sun is not up. */
  sunshine: number;
  /** Whether a closed ceiling of clouds is above it. */
  isGrey: boolean;
}

/**
 * Light that falls on the roof. Not a cone with an edge and a point, but long soft ellipses, which breathe one after
 * the other as if a thin haze went by. They come from the sun, are brightest just below it and fade towards the roof:
 * the other way round, it would be steam that rises from there. That it arrives can be seen on the panels.
 */
export function Sunlight({ id, places, sun, sunshine, isGrey }: Props) {
  const { x, y, dx, dy, half } = lightOf(places, sun);
  const { disc } = places;
  const through = isGrey ? raysThrough(sunshine) : 1;
  return (
    <g className={styles.through} style={{ '--through': round3(through) } as CSSProperties}>
      <g
        className={styles.light}
        style={{ '--bright': sunshine > 0 ? round3(0.16 + 0.84 * sunshine) : 0 } as CSSProperties}
        data-none={sunshine === 0 || through === 0 || undefined}
      >
        {RAYS.map(({ from, to, width, reach, full, light }, index) => {
          const start = { x: sun.x - dy * from * disc, y: sun.y + dx * from * disc };
          const end = { x: x - dy * to * half, y: y + dx * to * half };
          const [cx, cy] = [round((start.x + end.x) / 2), round((start.y + end.y) / 2)];
          const turn = (Math.atan2(end.y - start.y, end.x - start.x) * 180) / Math.PI - 90;
          return (
            <ellipse
              key={to}
              className={styles.ray}
              cx={cx}
              cy={cy}
              rx={round(half * width)}
              ry={round((Math.hypot(end.x - start.x, end.y - start.y) / 2) * reach)}
              transform={`rotate(${round(turn)} ${cx} ${cy})`}
              fill={`url(#${id}${light})`}
              style={
                {
                  '--full': full,
                  '--time': `${7 + index * 1.6}s`,
                  '--delay': `${-index * 2.3}s`,
                } as CSSProperties
              }
            />
          );
        })}
      </g>
    </g>
  );
}
