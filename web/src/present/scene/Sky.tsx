import type { CSSProperties } from 'react';
import type { Hour } from './hour';
import { onWay, type Places, round, round3 } from './places';
import styles from './Scene.module.css';

interface Props {
  id: string;
  places: Places;
  /** `null` if the values are not those of now. Then neither is what the sky would look like. */
  hour: Hour | null;
  /** From 0 to 1. */
  sunshine: number;
}

/** Stars, the way of the sun, and the sun or the moon on it. The colours behind are the background of the picture. */
export function Sky({ id, places, hour, sunshine }: Props) {
  const { way, disc } = places;
  const [rx, ry] = [(way.to - way.from) / 2, way.base - way.top];
  const line = `M${round(way.from)} ${round(way.base)}A${round(rx)} ${round(ry)} 0 0 1 ${round(way.to)} ${round(way.base)}`;
  const [sun, moon] = [onWay(places, hour?.sun ?? 0), onWay(places, hour?.moon ?? 0)];
  return (
    <>
      {hour && hour.stars > 0 && <Stars places={places} hour={hour} />}
      <path className={styles.way} d={line} data-day={hour?.isDay || undefined} />
      {hour && (
        <>
          {/* Both of them are always there, so that one goes while the other one comes. */}
          <g className={styles.fades} opacity={hour.isDay ? 1 : 0}>
            <circle
              className={styles.halo}
              cx={round(sun.x)}
              cy={round(sun.y)}
              r={round(disc * 6.5)}
              fill={`url(#${id}halo)`}
              style={{ '--sunshine': round3(sunshine) } as CSSProperties}
              data-none={sunshine === 0 || undefined}
            />
            <circle
              className={styles.sun}
              cx={round(sun.x)}
              cy={round(sun.y)}
              r={round(disc)}
              fill={`url(#${id}sun)`}
              data-none={sunshine === 0 || undefined}
            />
          </g>
          <circle
            className={`${styles.moon} ${styles.fades}`}
            cx={round(moon.x)}
            cy={round(moon.y)}
            r={round(disc * 0.84)}
            opacity={hour.isDay ? 0 : 1}
          />
        </>
      )}
    </>
  );
}

const STARS = 34;

/** Always at the same places, which look as if there were no order. None of them is behind a text or the moon. */
function Stars({ places, hour }: { places: Places; hour: Hour }) {
  const { room, disc, horizon } = places;
  const { texts, width, pad } = room;
  const moon = onWay(places, hour.moon);
  const height = Math.max(60, horizon - texts.top - 60);
  const stars = Array.from({ length: STARS }, (_, index) => ({
    x: (index * 137.5 + 31) % width,
    y: texts.top + ((index * index * 23.7 + index * 61) % height),
    isLarge: index % 3 === 0,
  })).filter(
    ({ x, y }) =>
      !(x > pad - 4 && x < texts.right + 8 && y < texts.bottom + 10) &&
      Math.hypot(x - moon.x, y - moon.y) > disc * 2.4,
  );
  // Lines without a length, whose round ends are what one sees.
  const draw = (isLarge: boolean) =>
    stars
      .filter((star) => star.isLarge === isLarge)
      .map(({ x, y }) => `M${round(x)} ${round(y)}h0`)
      .join('');
  return (
    <g className={styles.stars} opacity={round(hour.stars)}>
      <path d={draw(false)} />
      <path className={styles.twinkling} d={draw(true)} />
    </g>
  );
}
