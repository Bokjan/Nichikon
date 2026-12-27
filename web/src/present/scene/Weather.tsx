import { type CSSProperties, memo, type ReactNode } from 'react';
import { Fading } from '../Fading';
import { type Cloud, cloudsOf, greysOf, rainFrom } from './clouds';
import { type Cover, type Falling, isOvercast } from './cover';
import { highOf, LAYERS, type Layer, strokesOf, WIDE } from './falling';
import { discThrough } from './light';
import { type Places, type Point, round, round3 } from './places';
import { SHAPES } from './shapes';
import styles from './Weather.module.css';

/*
 * Clouds, rain and snow. Each of them is an element of its own that is drawn once and then only moved, unlike what is
 * within a drawing: some browsers draw all of that anew for each step. So this can go on all day.
 */

interface CloudsProps {
  id: string;
  places: Places;
  cover: Cover | null;
  sun: Point;
  /** How much of the light on them comes from its side, from 0 to 1. The rest is from the middle. */
  fromSun: number;
  /** From 0 to 1. None if the sun is not up. */
  sunshine: number;
}

/** Something that covers all of the picture. */
const Fade = ({ isShown, children }: { isShown: boolean; children: ReactNode }) => (
  <Fading isShown={isShown} className={styles.all}>
    {children}
  </Fading>
);

/** Between the sky with what is up there, and the hills. */
export function Clouds({ id, places, cover, sun, fromSun, sunshine }: CloudsProps) {
  const clouds = cover?.clouds ?? 0;
  const isGrey = isOvercast(clouds);
  const light = { sun: round(sun.x), fromSun: round3(fromSun) };
  return (
    <>
      <Fade isShown={isGrey}>
        <div className={styles.veil} />
      </Fade>
      <Scattered id={id} places={places} clouds={isGrey ? 0 : clouds} {...light} />
      <Fade isShown={!isGrey && clouds > 0 && sunshine > 0}>
        <Shimmer {...{ id, places, sun }} />
      </Fade>
      <Fade isShown={isGrey}>
        <Ceiling id={id} places={places} {...light} />
      </Fade>
      <Fade isShown={cover?.falling?.what === 'snow'}>
        <div className={styles.snowy} />
      </Fade>
      <Fade isShown={isGrey}>
        <Glow {...{ id, places, sun, sunshine }} />
      </Fade>
    </>
  );
}

/** In pixels of the usual size, as everything in the picture. */
const box = (x: number, y: number, width: number, height: number) =>
  ({
    '--x': round(x),
    '--y': round(y),
    '--w': round(width),
    '--h': round(height),
  }) as CSSProperties;

/** Where the sun is across the card, and how much of the light comes from there. */
interface Light {
  sun: number;
  fromSun: number;
}

const Scattered = memo(function Scattered({
  id,
  places,
  clouds,
  ...light
}: Light & { id: string; places: Places; clouds: number }) {
  return cloudsOf(places).map(({ key, ...cloud }, index) => (
    <Fade key={key} isShown={clouds >= cloud.from && clouds < cloud.until}>
      <OneCloud {...cloud} id={`${id}${key}`} index={index} {...light} />
    </Fade>
  ));
});

/** From how far to the side the light comes, from -1 at the left to 1. */
const sideOf = (x: number, { sun, fromSun }: Light) =>
  round3(fromSun * Math.max(-1, Math.min((sun - x) / 120, 1)));

/**
 * Its outline, which is in the shade at the lower edge, with light on each of its round parts, and a lower row of them in
 * front. All of it is gradients, since a filter would cost much more.
 */
function OneCloud({
  id,
  x,
  y,
  width,
  shape,
  far,
  isTurned,
  index,
  isGrey,
  ...light
}: Omit<Cloud, 'key'> & Light & { id: string; index: number; isGrey?: boolean }) {
  const { width: wide, height, outline, puffs, front } = SHAPES[shape];
  const scale = width / wide;
  // On the drawing, which may be turned.
  const side = (isTurned ? -1 : 1) * sideOf(x, light);
  return (
    <svg
      className={styles.cloud}
      viewBox={`-1 ${-height} ${wide + 2} ${height + 4}`}
      style={
        {
          ...box(
            x - width / 2 - scale,
            y - height * scale,
            width + 2 * scale,
            (height + 4) * scale,
          ),
          '--nth': index,
          '--far': far,
        } as CSSProperties
      }
      data-grey={isGrey}
      aria-hidden="true"
    >
      <linearGradient id={`${id}all`} x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" stopColor="var(--of-cloud)" />
        <stop offset="0.5" stopColor="var(--of-cloud)" />
        <stop offset="0.86" stopColor="var(--of-shade)" />
        <stop offset="1" stopColor="var(--of-shade)" stopOpacity="0.5" />
      </linearGradient>
      <radialGradient id={`${id}puff`} cx={round3(0.5 + side * 0.22)} cy="0.02" r="0.72">
        <stop offset="0" stopColor="var(--of-lit)" />
        <stop offset="0.45" stopColor="var(--of-lit)" stopOpacity="0.72" />
        <stop offset="1" stopColor="var(--of-lit)" stopOpacity="0" />
      </radialGradient>
      {/* Nothing is left of it at the lower edge. */}
      <linearGradient
        id={`${id}front`}
        gradientUnits="userSpaceOnUse"
        x1="0"
        y1={-height * 0.56}
        x2="0"
        y2="-2"
      >
        <stop offset="0" stopColor="var(--of-lit)" stopOpacity="0.95" />
        <stop offset="0.45" stopColor="var(--of-lit)" stopOpacity="0.6" />
        <stop offset="1" stopColor="var(--of-lit)" stopOpacity="0" />
      </linearGradient>
      <g transform={isTurned ? `translate(${wide}) scale(-1 1)` : undefined}>
        <path d={outline} fill={`url(#${id}all)`} />
        {puffs.map(([cx, cy, r]) => (
          <circle key={`${cx} ${cy}`} cx={cx} cy={cy} r={r} fill={`url(#${id}puff)`} />
        ))}
        {front && <path d={front} fill={`url(#${id}front)`} />}
      </g>
    </svg>
  );
}

const Ceiling = memo(function Ceiling({
  id,
  places,
  ...light
}: Light & { id: string; places: Places }) {
  return greysOf(places).map(({ key, ...cloud }, index) => (
    <OneCloud key={key} {...cloud} id={`${id}${key}`} index={index} {...light} isGrey />
  ));
});

/** The sun shines through a cloud that goes by, so that one always sees where it is. */
function Shimmer({ id, places, sun }: Pick<CloudsProps, 'id' | 'places' | 'sun'>) {
  const radius = places.disc * 2;
  return (
    <svg
      className={styles.shimmer}
      viewBox="-2 -2 4 4"
      style={box(sun.x - radius, sun.y - radius, 2 * radius, 2 * radius)}
      aria-hidden="true"
    >
      <radialGradient id={`${id}shimmer`}>
        <stop offset="0" stopColor="var(--sun-middle)" stopOpacity="0.7" />
        <stop offset="0.4" stopColor="var(--sun-edge)" stopOpacity="0.42" />
        <stop offset="0.56" stopColor="var(--sun-edge)" stopOpacity="0.2" />
        <stop offset="1" stopColor="var(--sun-edge)" stopOpacity="0" />
      </radialGradient>
      <circle r="2" fill={`url(#${id}shimmer)`} />
    </svg>
  );
}

/** The sun behind the clouds, which are thin there if much is generated. */
function Glow({ id, places, sun, sunshine }: Omit<CloudsProps, 'cover' | 'fromSun'>) {
  const radius = places.disc * 6;
  return (
    <svg
      className={styles.glow}
      viewBox="-6 -6 12 12"
      style={
        {
          ...box(sun.x - radius, sun.y - radius, 2 * radius, 2 * radius),
          '--through': round3(discThrough(sunshine)),
        } as CSSProperties
      }
      aria-hidden="true"
    >
      <radialGradient id={`${id}glow`}>
        <stop offset="0" stopColor="var(--glow)" stopOpacity="0.95" />
        <stop offset="0.16" stopColor="var(--glow)" stopOpacity="0.85" />
        <stop offset="0.22" stopColor="var(--glow)" stopOpacity="0.5" />
        <stop offset="0.5" stopColor="var(--glow)" stopOpacity="0.2" />
        <stop offset="1" stopColor="var(--glow)" stopOpacity="0" />
      </radialGradient>
      <circle r="6" fill={`url(#${id}glow)`} />
    </svg>
  );
}

/** In front of everything but the texts, down to the ground. */
export const Fall = memo(function Fall({
  places,
  falling,
}: {
  places: Places;
  falling: Falling | null;
}) {
  const { left, beside, usual } = rainFrom(places);
  const { ground } = places.room;
  const place = {
    '--left': round(left),
    '--beside': round(beside - usual),
    ...box(0, usual, places.room.width, ground - usual),
  } as CSSProperties;
  return (['rain', 'snow'] as const).map((what) => (
    <div key={what} className={styles.fall} data-what={what} style={place}>
      {LAYERS.map((layer) => (
        <Fade key={layer} isShown={falling?.what === what && falling.strength >= layer}>
          <Pattern what={what} layer={layer} height={ground - usual} width={places.room.width} />
        </Fade>
      ))}
    </div>
  ));
});

interface PatternProps {
  what: Falling['what'];
  layer: Layer;
  width: number;
  height: number;
}

/** One pattern again and again, so that nobody sees when it goes back to where it began. */
const Pattern = memo(function Pattern({ what, layer, width, height }: PatternProps) {
  // Rain is slanted, and what is wider than the card is for that.
  const high = highOf(what, layer);
  const all = { width: width + height * 0.2, height: height + high };
  const places: Point[] = [];
  for (let x = 0; x < all.width; x += WIDE) {
    for (let y = 0; y < all.height; y += high) places.push({ x, y });
  }
  return (
    <div className={styles.slant}>
      <svg
        className={styles.pattern}
        viewBox={`0 0 ${round(all.width)} ${round(all.height)}`}
        style={
          { '--w': round(all.width), '--h': round(all.height), '--high': high } as CSSProperties
        }
        data-layer={layer}
        aria-hidden="true"
      >
        {strokesOf(what, layer).map(({ size, at }) => (
          <path
            key={size}
            strokeWidth={size}
            d={places
              .flatMap(({ x, y }) =>
                at.map((drop) => `M${round(x + drop.x)} ${round(y + drop.y)}v${drop.length}`),
              )
              .join('')}
          />
        ))}
      </svg>
    </div>
  );
});
