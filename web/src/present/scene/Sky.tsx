import type { CSSProperties } from 'react';
import type { Hour, Moon } from './hour';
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

/** Stars, the way of the sun and the moon, and what of them is up. The colours behind are the background of the picture. */
export function Sky({ id, places, hour, sunshine }: Props) {
  const { way, disc } = places;
  const [rx, ry] = [(way.to - way.from) / 2, way.base - way.top];
  const line = `M${round(way.from)} ${round(way.base)}A${round(rx)} ${round(ry)} 0 0 1 ${round(way.to)} ${round(way.base)}`;
  const sun = onWay(places, hour?.sun ?? 0);
  return (
    <>
      {hour && hour.stars > 0 && <Stars places={places} hour={hour} />}
      <path className={styles.way} d={line} data-day={hour?.isDay || undefined} />
      {hour && (
        <>
          {/* It is always there, so that it can fade. */}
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
          {hour.moon && <MoonDisc id={id} places={places} moon={hour.moon} />}
        </>
      )}
    </>
  );
}

/** Of the moon, in radii of the sun. */
const MOON = 0.84;
/** Of its width, in the middle. A thinner crescent would not be recognized on a phone, or on the light sky. */
const LEAST_LIT = 0.12;

/**
 * The right side is lit while the moon waxes and the left one while it wanes, as everybody in Japan knows it from looking
 * up. That is on purpose, although the picture looks to the north, with the sun going down on the left: by that, the lit
 * side would be the other one, and would only seem to be a mistake.
 */
function MoonDisc({ id, places, moon }: { id: string; places: Places; moon: Moon }) {
  const { x, y } = onWay(places, moon.way);
  const radius = places.disc * MOON;
  const lit = Math.max(moon.lit, LEAST_LIT);
  // Down along the edge, and up along the border of the shade: half an ellipse, on the lit side of the middle or beyond.
  const down = moon.isWaxing ? 1 : 0;
  const up = lit > 0.5 ? down : 1 - down;
  const [edge, shade] = [round3(radius), round3(radius * Math.abs(1 - 2 * lit))];
  // The ends are exactly two radii apart. A tenth of a pixel less, and each side would be a whole one flatter.
  const top = `${round(x)} ${round3(round(y) - edge)}`;
  return (
    <g className={styles.fades} opacity={round3(moon.clear)}>
      <circle cx={round(x)} cy={round(y)} r={edge} fill={`url(#${id}shaded)`} />
      <path
        className={styles.moon}
        d={`M${top}a${edge} ${edge} 0 0 ${down} 0 ${2 * edge}a${shade} ${edge} 0 0 ${up} 0 ${-2 * edge}z`}
      />
    </g>
  );
}

const STARS = 34;

/** Always at the same places, which look as if there were no order. None of them is behind a text or the moon. */
function Stars({ places, hour }: { places: Places; hour: Hour }) {
  const { room, disc, horizon } = places;
  const { texts, width, pad } = room;
  const moon = hour.moon && onWay(places, hour.moon.way);
  // It grows while the moon comes out, so that the stars around it do not all go at once.
  const free = disc * 2.4 * (hour.moon?.clear ?? 0);
  const height = Math.max(60, horizon - texts.top - 60);
  const stars = Array.from({ length: STARS }, (_, index) => ({
    x: (index * 137.5 + 31) % width,
    y: texts.top + ((index * index * 23.7 + index * 61) % height),
    isLarge: index % 3 === 0,
  })).filter(
    ({ x, y }) =>
      !(x > pad - 4 && x < texts.right + 8 && y < texts.bottom + 10) &&
      !(moon && Math.hypot(x - moon.x, y - moon.y) < free),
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
