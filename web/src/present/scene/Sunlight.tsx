import type { CSSProperties } from 'react';
import { lightOf, type Places, type Point, round, round3 } from './places';
import styles from './Scene.module.css';

/**
 * Beside each other, across the way of the light, in halves of its width: where the middle is, and how wide and how
 * bright it is. A wide one, and three narrow ones in it.
 */
const RAYS = [
  { aside: 0, width: 1.05, full: 0.95 },
  { aside: -0.5, width: 0.36, full: 0.42 },
  { aside: 0.04, width: 0.3, full: 0.5 },
  { aside: 0.52, width: 0.4, full: 0.42 },
];

interface Props {
  id: string;
  places: Places;
  sun: Point;
  /** From 0 to 1. None if the sun is not up. */
  sunshine: number;
}

/**
 * Light that falls on the roof. Not a cone with an edge and a point, but long soft ellipses, which breathe one after
 * the other as if a thin haze went by.
 */
export function Sunlight({ id, places, sun, sunshine }: Props) {
  const { x, y, length, dx, dy, half } = lightOf(places, sun);
  const turn = (Math.atan2(dy, dx) * 180) / Math.PI - 90;
  // A little beyond the middle, so that it is brightest near the roof and begins below the sun.
  const middle = { x: sun.x + (x - sun.x) * 0.62, y: sun.y + (y - sun.y) * 0.62 };
  return (
    <g
      className={styles.light}
      style={{ '--bright': sunshine > 0 ? round3(0.16 + 0.84 * sunshine) : 0 } as CSSProperties}
      data-none={sunshine === 0 || undefined}
    >
      {RAYS.map(({ aside, width, full }, index) => {
        const cx = round(middle.x - dy * aside * half * 0.72);
        const cy = round(middle.y + dx * aside * half * 0.72);
        return (
          <ellipse
            key={aside}
            className={styles.ray}
            cx={cx}
            cy={cy}
            rx={round(half * width)}
            ry={round(length * 0.58)}
            // They spread a little.
            transform={`rotate(${round(turn - aside * 9)} ${cx} ${cy})`}
            fill={`url(#${id}ray)`}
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
  );
}
