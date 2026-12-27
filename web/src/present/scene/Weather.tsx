import { type CSSProperties, memo, type ReactNode } from 'react';
import { Fading } from '../Fading';
import { type Cloud, ceilingOf, cloudsOf, DRIFT, rainFrom } from './clouds';
import { type Cover, type Falling, isOvercast } from './cover';
import { highOf, LAYERS, type Layer, strokesOf, WIDE } from './falling';
import { type Places, type Point, round, round3 } from './places';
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
export function Clouds({ id, places, cover, sun, sunshine }: CloudsProps) {
  const clouds = cover?.clouds ?? 0;
  const isGrey = isOvercast(clouds);
  return (
    <>
      <Fade isShown={isGrey}>
        <div className={styles.veil} />
      </Fade>
      <Scattered places={places} clouds={isGrey ? 0 : clouds} />
      <Fade isShown={isGrey}>
        <Ceiling places={places} />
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

/** Of 120 x 48, with a flat lower edge. */
const SHAPES = [
  'M12 48a12 12 0 0 1 0-24h3A17 17 0 0 1 42 13A22 22 0 0 1 82 14A16 16 0 0 1 104 24h4a12 12 0 0 1 0 24z',
  'M11 48a11 11 0 0 1 0-22h8A15 15 0 0 1 36 15A19 19 0 0 1 71 11A15 15 0 0 1 93 24h16a12 12 0 0 1 0 24z',
];

const Scattered = memo(function Scattered({ places, clouds }: { places: Places; clouds: number }) {
  return cloudsOf(places).map((cloud, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: each of them always has the same place
    <Fade key={index} isShown={clouds >= cloud.from}>
      <OneCloud {...cloud} index={index} />
    </Fade>
  ));
});

function OneCloud({ x, y, width, shape, index }: Cloud & { index: number }) {
  const height = width * 0.4;
  return (
    <svg
      className={styles.cloud}
      viewBox="0 0 120 48"
      style={
        { ...box(x - width / 2, y - height / 2, width, height), '--nth': index } as CSSProperties
      }
      aria-hidden="true"
    >
      <path d={SHAPES[shape]} />
    </svg>
  );
}

const Ceiling = memo(function Ceiling({ places }: { places: Places }) {
  const width = places.room.width + 2 * DRIFT;
  return ceilingOf(places).map(({ path, height }, index) => (
    <svg
      // biome-ignore lint/suspicious/noArrayIndexKey: each of them always has the same place
      key={index}
      className={styles.layer}
      viewBox={`0 0 ${round(width)} ${height}`}
      style={{ ...box(-DRIFT, 0, width, height), '--nth': index } as CSSProperties}
      data-layer={index}
      aria-hidden="true"
    >
      <path d={path} />
    </svg>
  ));
});

/** From here on, the sun can be seen through the clouds, up to where it is as clear as it gets. */
const THROUGH = { from: 0.35, to: 0.7 };

/**
 * The clouds are thin where the sun is if much is generated. The forecast is for some square kilometres and the power is
 * from here, so both can be right.
 */
function Glow({ id, places, sun, sunshine }: Omit<CloudsProps, 'cover'>) {
  const { from, to } = THROUGH;
  const through = Math.min(Math.max((sunshine - from) / (to - from), 0), 1);
  const radius = places.disc * 6;
  return (
    <svg
      className={styles.glow}
      viewBox="-6 -6 12 12"
      style={
        {
          ...box(sun.x - radius, sun.y - radius, 2 * radius, 2 * radius),
          '--through': round3(through),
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
