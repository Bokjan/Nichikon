import {
  type CSSProperties,
  type RefObject,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { batteryStream, gridStream, NO_POWERS } from '../../energy/streams';
import { formatPower, usedPower } from '../../format';
import { Badge } from '../../ui/Badge';
import { BatteryFacts, MostToday } from '../beside';
import { PictureWords } from '../PictureWords';
import type { PictureProps } from '../pictures';
import { coverOf, isOvercast } from './cover';
import { BatteryUnit, Garden, House } from './House';
import { fromSunOf, type Hour, hourAt } from './hour';
import { Lines } from './Lines';
import { lampsOf, sunshineOf } from './light';
import { Neighbourhood } from './Neighbourhood';
import { Pole } from './Pole';
import { depthsOf, onWay, placesOf, type Room, round, USUAL_ROOM } from './places';
import styles from './Scene.module.css';
import { Sky } from './Sky';
import { Sunlight } from './Sunlight';
import { Clouds, Fall } from './Weather';

/**
 * The home below the sky of its hour. The power of the sun is light, that of the house is in its windows, and what
 * goes to and from the grid and the battery is below the ground. As in the other pictures, each number was measured,
 * and nothing says which part goes where.
 *
 * The texts are placed by the style sheet, and the picture gets what they leave. So a large text takes something from
 * the sky, and never the other way round.
 */
export default function Scene({
  reading,
  isStale,
  isIslanded,
  minute,
  timeZone,
  highest,
  weather,
  large,
}: PictureProps) {
  const id = useId();
  const solar = useRef<HTMLDivElement>(null);
  const depth = useRef<HTMLDivElement>(null);
  const room = useRoom(solar, depth);
  const places = useMemo(() => placesOf(room), [room]);
  const position = weather?.position ?? undefined;
  const now = useMemo(() => hourAt(minute, timeZone, position), [minute, timeZone, position]);
  // Old values are of another time, and so the picture has none.
  const hour = isStale ? null : now;
  const cover = useMemo(() => coverOf(weather), [weather]);
  const powers = reading ?? NO_POWERS;
  const used = usedPower(powers.house_power_w);
  const lamps = isStale ? 0 : lampsOf(used);
  const sunshine = isStale ? 0 : sunshineOf(powers.pv_power_w);
  const isGrey = cover !== null && isOvercast(cover.clouds);
  const sun = onWay(places, now.sun);
  const isOff = isIslanded && !isStale;
  const { ground, width } = room;
  const { strip } = depthsOf(places);
  const view = `0 0 ${round(width)} ${round(ground + strip)}`;
  return (
    <div className={styles.whole} data-stale={isStale || undefined}>
      <PictureWords reading={reading} highest={highest} />
      <div
        className={styles.scenery}
        style={{ ...colorsOf(hour), '--height': round(ground + strip) } as CSSProperties}
      >
        <svg className={styles.drawing} viewBox={view} aria-hidden="true">
          <Gradients id={id} height={ground + strip} />
          <Sky {...{ id, places, hour, sunshine }} />
        </svg>
        {/* They have the colours of an hour. */}
        {hour && (
          <Clouds
            {...{ id, places, cover, sun }}
            fromSun={fromSunOf(hour)}
            sunshine={hour.isDay ? sunshine : 0}
          />
        )}
        <svg className={styles.drawing} viewBox={view} aria-hidden="true">
          <Neighbourhood places={places} />
          {hour && (
            <path
              className={styles.haze}
              d={`M0 0h${round(width)}v${round(ground)}H0z`}
              data-grey={isGrey || undefined}
            />
          )}
          <Pole places={places} isOff={isOff} />
          <House
            {...{ id, places, lamps, sunshine }}
            isNight={hour?.isDay === false}
            sunSide={sun.x < places.house.x ? 'left' : 'right'}
          />
          <Garden places={places} />
          <BatteryUnit
            id={id}
            places={places}
            percent={reading?.soc_percent ?? null}
            change={isStale ? 'none' : batteryStream(reading?.battery_power_w ?? null).direction}
          />
          <Sunlight {...{ id, places, sun, isGrey }} sunshine={hour?.isDay ? sunshine : 0} />
          <path className={styles.earth} d={`M0 ${round(ground)}h${round(width)}v${strip}H0z`} />
        </svg>
        {hour && <Fall places={places} falling={cover?.falling ?? null} />}
      </div>
      <div ref={solar} className={styles.solar} aria-hidden="true">
        <div className={styles.heading}>
          <p className={styles.name}>発電</p>
          {reading?.output_restrained && <Badge>出力抑制中</Badge>}
        </div>
        <Amount watts={powers.pv_power_w} />
        <MostToday of="発電" watts={highest.solar} />
      </div>
      <div className={styles.space} />
      <div ref={depth} className={styles.depth}>
        <Lines {...{ places, reading, isStale, isOff }} />
      </div>
      <div className={styles.names} aria-hidden="true">
        <div>
          <p className={styles.name}>{gridStream(powers.grid_power_w).label}</p>
          <Amount watts={powers.grid_power_w} />
          {isOff && <p className={styles.off}>自立運転中</p>}
        </div>
        <div className={styles.main}>
          <p className={styles.name}>消費</p>
          <Amount watts={used} />
          <MostToday of="消費" watts={highest.house} />
        </div>
        <div>
          <p className={styles.name}>{batteryStream(powers.battery_power_w).label}</p>
          <Amount watts={powers.battery_power_w} />
        </div>
      </div>
      {large && (
        <div className={styles.foot}>
          <BatteryFacts
            reading={reading}
            estimate={large.estimate}
            isStale={isStale}
            shape="below-bar"
          />
        </div>
      )}
    </div>
  );
}

function Amount({ watts }: { watts: number | null }) {
  return (
    <p className={styles.number}>
      {formatPower(watts)}
      {watts !== null && <span className={styles.unit}>kW</span>}
    </p>
  );
}

/** What the style sheet has for each phase. */
const COLORS = [
  ...['top', 'mid', 'low', 'ink', 'wall', 'wood', 'roof', 'leaf'],
  ...['lit', 'cloud', 'shade', 'grey'],
];

/** The colours of an hour, mixed from those of the two phases that it lies between. */
function colorsOf(hour: Hour | null): CSSProperties {
  const { from, to, part } = hour ?? { from: 'old', to: 'old', part: 0 };
  const percent = `${round(part * 100)}%`;
  return Object.fromEntries(
    COLORS.map((name) => [
      `--${name}`,
      from === to
        ? `var(--${from}-${name})`
        : `color-mix(in oklab, var(--${to}-${name}) ${percent}, var(--${from}-${name}))`,
    ]),
  );
}

function Gradients({ id, height }: { id: string; height: number }) {
  const stops = (color: string, all: readonly (readonly [offset: number, opacity: number])[]) =>
    all.map(([offset, opacity]) => (
      <stop key={offset} offset={offset} stopColor={`var(--${color})`} stopOpacity={opacity} />
    ));
  return (
    <defs>
      <radialGradient id={`${id}sun`}>
        <stop offset="0" stopColor="var(--sun-middle)" />
        <stop offset="1" stopColor="var(--sun-edge)" />
      </radialGradient>
      <radialGradient id={`${id}halo`}>
        {stops('shine', [
          [0, 0.75],
          [0.22, 0.42],
          [0.5, 0.14],
          [1, 0],
        ])}
      </radialGradient>
      {/* The side of the moon without light: like the sky at the same height, only a little brighter. */}
      <linearGradient
        id={`${id}shaded`}
        gradientUnits="userSpaceOnUse"
        x1="0"
        y1="0"
        x2="0"
        y2={round(height)}
      >
        <stop offset="0" stopColor="var(--shaded-top)" />
        <stop offset="0.55" stopColor="var(--shaded-mid)" />
        <stop offset="1" stopColor="var(--shaded-low)" />
      </linearGradient>
      {/* Brightest near their upper end, which is just below the sun. */}
      <radialGradient id={`${id}wide`} fy="0.2">
        {stops('ray', [[0, 0.5]])}
        {stops('ray-around', [
          [0.35, 0.3],
          [0.75, 0.1],
          [1, 0],
        ])}
      </radialGradient>
      <radialGradient id={`${id}narrow`} fy="0.2">
        {stops('ray', [[0, 0.6]])}
        {stops('ray-around', [
          [0.4, 0.36],
          [0.75, 0.15],
          [1, 0],
        ])}
      </radialGradient>
      {/* As wide as what it is for, which is not upright. */}
      <linearGradient
        id={`${id}gleam`}
        gradientUnits="userSpaceOnUse"
        x1="-14"
        y1="-141"
        x2="42"
        y2="-131"
      >
        {stops('gleam', [
          [0, 0],
          [0.5, 0.85],
          [1, 0],
        ])}
      </linearGradient>
      <linearGradient id={`${id}inside`} x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" stopColor="var(--inside-top)" />
        <stop offset="1" stopColor="var(--inside-bottom)" />
      </linearGradient>
      <radialGradient id={`${id}lamp`}>
        {stops('lamp', [
          [0, 0.5],
          [1, 0],
        ])}
      </radialGradient>
    </defs>
  );
}

type Place = RefObject<HTMLElement | null>;

/** What the texts leave, whenever that changes. Before anything is shown, it is measured once. */
function useRoom(solar: Place, depth: Place): Room {
  const [room, setRoom] = useState(USUAL_ROOM);
  useLayoutEffect(() => {
    const [texts, below, card] = [solar.current, depth.current, solar.current?.closest('section')];
    if (!texts || !below || !card) return;
    const measure = () => {
      const next = measureRoom(card, texts, below);
      setRoom((last) => (next && JSON.stringify(next) !== JSON.stringify(last) ? next : last));
    };
    measure();
    // Each part can change without the card, and moves what is below it.
    const observer = new ResizeObserver(measure);
    for (const part of [card, ...(texts.parentElement?.children ?? [])]) observer.observe(part);
    return () => observer.disconnect();
  }, [solar, depth]);
  return room;
}

/** `null` as long as it has no size. */
function measureRoom(card: HTMLElement, solar: HTMLElement, below: HTMLElement): Room | null {
  if (card.clientWidth === 0) return null;
  const px = Number.parseFloat(getComputedStyle(card).getPropertyValue('--px')) || 1;
  const units = (length: number) => round(length / px);
  const edge = card.getBoundingClientRect();
  // The picture begins within the border of the card.
  const [left, top] = [edge.left + card.clientLeft, edge.top + card.clientTop];
  const [texts, depth] = [solar.getBoundingClientRect(), below.getBoundingClientRect()];
  return {
    width: units(card.clientWidth),
    pad: units(texts.left - left),
    ground: units(depth.top - top),
    depth: units(depth.height),
    texts: {
      top: units(texts.top - top),
      right: units(texts.right - left),
      bottom: units(texts.bottom - top),
    },
  };
}
