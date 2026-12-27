import { type CSSProperties, memo } from 'react';
import { type Direction, fillOf } from '../../energy/streams';
import { LENGTH, moving, WAVES, WAY, WaveGradient } from '../Waves';
import { type Places, round, round3, stand } from './places';
import styles from './Scene.module.css';

/*
 * The home from the front, in units of which 21 are a metre: two storeys below a hipped roof, with the lower eaves on
 * the left, a balcony, a wooden entrance and a large window to the garden. (0, 0) is the ground in the middle.
 */

/** Boards beside each other, as one line for each of them. */
function boards(from: number, to: number, top: number, bottom: number): string {
  let path = '';
  for (let x = from; x <= to; x += 4) path += `M${x} ${top}V${bottom}`;
  return path;
}
const ENTRANCE_BOARDS = boards(36, 60, -56, 0);
const BALCONY_BOARDS = boards(28, 84, -81, -62);

/** Two rows of panels, each of them 22 x 13.5 with a gap of 2. */
const PANELS = [
  ...Array.from({ length: 7 }, (_, index) => `M${-69 + index * 24}-134.5h22v13.5h-22z`),
  ...Array.from({ length: 5 }, (_, index) => `M${-45 + index * 24}-150.5h22v13.5h-22z`),
].join('');

const UPPER_WINDOWS = 'M-56-102h52v25h-52zM30-104h52v34h-52z';
const GARDEN_WINDOW = 'M-92-47h76v43h-76z';
const SMALL_WINDOW = 'M74-44h16v12h-16z';
const DOOR_LIGHT = 'M17-38h3v26h-3z';
const LOWER_WINDOWS = GARDEN_WINDOW + SMALL_WINDOW + DOOR_LIGHT;
const FRAMES = `${UPPER_WINDOWS}${GARDEN_WINDOW}${SMALL_WINDOW}M-73-47V-4M-54-47V-4M-35-47V-4M-38.7-102v25M-21.3-102v25M56-104v34`;

interface Props {
  id: string;
  places: Places;
  /** How bright the windows are, from 0 to 1. */
  lamps: number;
  /** The same of the light on the panels. */
  sunshine: number;
  isNight: boolean;
  /** The side of the house on which the sun is. */
  sunSide: 'left' | 'right';
}

export function House({ id, places, lamps, sunshine, isNight, sunSide }: Props) {
  return (
    <g transform={stand(places, places.house)}>
      <ellipse
        className={styles.fades}
        cx="-40"
        cy="-22"
        rx="120"
        ry="62"
        fill={`url(#${id}lamp)`}
        opacity={isNight ? round3(lamps) : 0}
      />
      <Walls />
      <path className={styles.glass} d={UPPER_WINDOWS + LOWER_WINDOWS} />
      {/* Light. Two of them, since its colours go from the top of a storey to the bottom. */}
      <g opacity={lamps > 0 ? round3(0.35 + 0.65 * lamps ** 0.8) : 0}>
        <path d={UPPER_WINDOWS} fill={`url(#${id}inside)`} />
        <path d={LOWER_WINDOWS} fill={`url(#${id}inside)`} />
      </g>
      <Front />
      <path className={styles.panels} d={PANELS} />
      <Reflection id={id} sunshine={sunshine} sunSide={sunSide} />
      <path className={styles.edge} d="M-90-118H118" />
    </g>
  );
}

const Walls = memo(function Walls() {
  return (
    <>
      <path className={styles.wall} d="M-104-60h204V0h-204zM-72-116h172v58h-172z" />
      {/* The entrance with its door, and the shade in which the balcony is. */}
      <path className={styles.wood} d="M4-56h58V0h-58z" />
      <path className={styles.boards} d={ENTRANCE_BOARDS} />
      <path className={styles.door} d="M10-43h20V0h-20z" />
      <path className={styles.shade} opacity="0.13" d="M24-107h64v45h-64z" />
    </>
  );
});

/** What is in front of the light. */
const Front = memo(function Front() {
  return (
    <>
      <path className={styles.frames} d={FRAMES} />
      {/* Curtains, and a lamp above the table. */}
      <path
        className={styles.wall}
        opacity="0.34"
        d="M-92-47h9v43h-9zM-25-47h9v43h-9zM-56-102h6v25h-6zM-10-102h6v25h-6z"
      />
      <path className={styles.lamp} d="M-63.5-47v11M-68-32a4.5 4.5 0 0 1 9 0z" />
      {/* The balcony. */}
      <path className={styles.wood} d="M24-83h64v21h-64z" />
      <path className={styles.boards} d={BALCONY_BOARDS} />
      {/* Below the eaves it is darker. */}
      <path className={styles.shade} opacity="0.28" d="M-72-114h172v7h-172zM-104-56h204v6h-204z" />
      {/* The lower eaves and the roof. */}
      <path
        className={styles.roof}
        d="M-116-57l12-8H100l12 8v3H-116zM-90-114v-4L-46-158H74L118-118v4z"
      />
      {/* The deck to the garden, and a step at the door. */}
      <path className={styles.deck} d="M-98-4h88v4h-88z" />
      <path className={styles.step} d="M6-3h32v3h-32z" />
    </>
  );
});

/** The sun in the panels, with a gleam that wanders over them, and on the edges of the roof. */
function Reflection({ id, sunshine, sunSide }: Pick<Props, 'id' | 'sunshine' | 'sunSide'>) {
  const slope = sunSide === 'left' ? 'M-90-118-46-158' : 'M74-158 118-118';
  return (
    <g
      className={styles.reflection}
      style={{ '--bright': sunshine > 0 ? round3(0.2 + 0.8 * sunshine) : 0 } as CSSProperties}
      data-none={sunshine === 0 || undefined}
    >
      <path className={styles.shining} d={PANELS} />
      <clipPath id={`${id}panels`}>
        <path d={PANELS} />
      </clipPath>
      <g clipPath={`url(#${id}panels)`}>
        <path className={styles.gleam} d="M-24-119 6-153H52L22-119z" fill={`url(#${id}gleam)`} />
      </g>
      <path className={styles.lit} d={`M-46-158H74${slope}`} />
    </g>
  );
}

/** Plants as an architect draws them: crowns through which the branches can be seen. */
export const Garden = memo(function Garden({ places }: { places: Places }) {
  return (
    <g transform={stand(places, places.house)} className={styles.garden}>
      <path
        opacity="0.82"
        d="M-124-104c13 0 20 20 19 40-1 18-9 30-20 30s-19-13-19-31c0-20 8-39 20-39z"
      />
      <path
        opacity="0.72"
        d="M-108-76c9 0 14 13 13 27-1 12-7 21-14 21s-13-9-13-22c0-14 6-26 14-26z"
      />
      <path
        className={styles.branches}
        d="M-119 0C-119-30-123-60-124-88M-120-28C-117-40-111-50-108-62M-121-42C-126-50-131-55-134-64M-122-62C-119-68-116-72-115-78"
      />
      {/* Bushes at the window and at the pole. */}
      <path
        opacity="0.9"
        d="M60 0c0-9 5-14 11-14s10 6 11 14zM76 0c0-6 5-10 10-10s10 4 10 10zM-152 0c0-7 5-11 11-11s11 4 11 11zM-137 0c0-5 4-8 8-8s8 3 8 8z"
      />
    </g>
  );
});

/** All of the window with lines, as everywhere where something is not known. Without any, it would be empty. */
const GAUGE_HATCHING = Array.from({ length: 7 }, (_, index) => `M-7 ${-43 + index * 5}l9-9`).join(
  '',
);

/** The height of the charge if the battery is full. */
const FULL = 40;

interface BatteryUnitProps {
  id: string;
  places: Places;
  percent: number | null;
  /** Whether it is being charged or discharged. */
  change: Direction;
}

/** The battery as the makers build it: a slim cabinet on feet beside the wall, with its charge in a window. */
export function BatteryUnit({ id, places, percent, change }: BatteryUnitProps) {
  const part = fillOf(percent);
  return (
    <g transform={stand(places, places.battery)}>
      <path className={styles.feet} d="M-12-3h5v3h-5zM7-3h5v3h-5z" />
      <rect className={styles.wall} x="-16" y="-66" width="32" height="63" rx="2.5" />
      <path
        className={styles.shade}
        opacity="0.16"
        d="M-16-63.5a2.5 2.5 0 0 1 2.5-2.5h27a2.5 2.5 0 0 1 2.5 2.5V-61h-32zM9-61h7v58h-7z"
      />
      <rect className={styles.gauge} x="-9" y="-54" width="13" height="44" rx="2" />
      {percent === null ? (
        <path className={styles.unknown} d={GAUGE_HATCHING} />
      ) : (
        // The least amount can still be seen.
        <g
          className={styles.level}
          style={{ transform: `scaleY(${part > 0 ? round(Math.max(part, 0.04) * 100) / 100 : 0})` }}
        >
          <rect x="-7" y={-12 - FULL} width="9" height={FULL} rx="1" />
          {part > 0 && change !== 'none' && (
            <g
              data-change={change}
              transform={change === 'to_house' ? `matrix(1 0 0 -1 0 ${-24 - FULL})` : undefined}
            >
              <WaveGradient id={`${id}wave`} from={[0, 1]} to={[0, 0]} />
              {WAVES.map((wave) => (
                <rect
                  key={wave}
                  {...moving(`translateY(${-WAY * FULL}px)`)}
                  x="-7"
                  y={-12 - LENGTH * FULL}
                  width="9"
                  height={LENGTH * FULL}
                  fill={`url(#${id}wave)`}
                />
              ))}
            </g>
          )}
        </g>
      )}
    </g>
  );
}
