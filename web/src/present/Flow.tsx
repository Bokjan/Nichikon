import type { CSSProperties, ReactNode } from 'react';
import {
  batteryStream,
  gridStream,
  NO_POWERS,
  type Stream,
  solarStream,
  thickness,
} from '../energy/streams';
import { formatPower, isFlowing, usedPower } from '../format';
import { PLACE_ICONS } from '../layout/icons';
import { Badge } from '../ui/Badge';
import { BatteryFacts, ChargeRing, MostToday } from './beside';
import styles from './Flow.module.css';
import type { PictureProps } from './pictures';

/** Of the sun, from which on it shines as brightly as it can. Few homes have more. */
const BRIGHTEST_W = 6000;

/** By the root, as the eye sees light: a little of it can already be seen. */
const glowOf = (watts: number) => Math.min(Math.sqrt(watts / BRIGHTEST_W), 1);

/**
 * The flow of power as a cross, in the arrangement that the app of the vendor has: the sun above the
 * house, the grid to its left and the battery below.
 *
 * Each number is one that the device has measured. How much of the solar power goes into the battery,
 * for example, is not known, and so the lines all end at the house.
 */
export function Flow({ reading, isStale, large }: PictureProps) {
  const { pv_power_w, grid_power_w, house_power_w, battery_power_w } = reading ?? NO_POWERS;
  const solar = solarStream(pv_power_w);
  const grid = gridStream(grid_power_w);
  const battery = batteryStream(battery_power_w);
  const used = usedPower(house_power_w);
  const restraint = reading?.output_restrained && <Badge>出力抑制中</Badge>;
  return (
    <div
      className={styles.whole}
      data-stale={isStale || undefined}
      data-large={large !== undefined || undefined}
    >
      <div className={styles.flow}>
        <Node place="solar" stream={solar} watts={pv_power_w}>
          {large && !isStale && isFlowing(pv_power_w) && (
            <span
              className={styles.glow}
              style={{ '--strength': glowOf(pv_power_w) } as CSSProperties}
              aria-hidden="true"
            />
          )}
        </Node>
        {large ? (
          <div className={styles.beside} data-place="solar">
            <MostToday of="発電" watts={large.highest.solar} />
            {restraint && <p>{restraint}</p>}
          </div>
        ) : (
          <p className={styles.restraint}>{restraint}</p>
        )}
        <Line place="solar" stream={solar} watts={pv_power_w} isMoving={!isStale} />
        <Node place="grid" stream={grid} watts={grid_power_w} />
        <Line place="grid" stream={grid} watts={grid_power_w} isMoving={!isStale} />
        <Node
          place="house"
          // Not a line of its own, but what comes out of the others.
          stream={{
            label: '消費',
            place: 'house',
            direction: isFlowing(used) ? 'to_house' : 'none',
          }}
          watts={used}
        />
        {large && (
          <div className={styles.beside} data-place="house">
            <MostToday of="消費" watts={large.highest.house} />
          </div>
        )}
        <Line place="battery" stream={battery} watts={battery_power_w} isMoving={!isStale} />
        <Node place="battery" stream={battery} watts={battery_power_w}>
          {large && (
            <span className={styles.ring}>
              <ChargeRing reading={reading} isStale={isStale} />
            </span>
          )}
        </Node>
        {large && (
          <div className={styles.beside} data-place="battery">
            <BatteryFacts reading={reading} estimate={large.estimate} isStale={isStale} />
          </div>
        )}
      </div>
    </div>
  );
}

interface NodeProps {
  place: keyof typeof PLACE_ICONS;
  stream: Stream;
  watts: number | null;
  /** Around it. */
  children?: ReactNode;
}

function Node(props: NodeProps) {
  const { place, watts, children } = props;
  const { label, place: color, direction } = props.stream;
  const Icon = PLACE_ICONS[place];
  return (
    <p
      className={styles.node}
      data-place={place}
      data-color={color}
      data-idle={direction === 'none' || undefined}
    >
      <Icon />
      <span className={styles.name}>{label}</span>{' '}
      <span className={styles.number}>{formatPower(watts)}</span>
      {/* Its line stays without it, so that nothing moves. */}
      <span className={styles.unit}>{watts !== null && ' kW'}</span>
      {children}
    </p>
  );
}

/** The side of the house on which something is. */
const TOWARDS_HOUSE = { solar: 'down', grid: 'right', battery: 'up' } as const;
const OPPOSITE = { down: 'up', right: 'left', up: 'down' } as const;

interface LineProps {
  place: keyof typeof TOWARDS_HOUSE;
  stream: Stream;
  watts: number | null;
  /** If anything flows. */
  isMoving: boolean;
}

/**
 * Decoration: the names of the nodes already say where the power flows. If that is not known, there
 * is no line at all, since a thin one says that nothing flows.
 */
function Line({ place, stream: { place: color, direction }, watts, isMoving }: LineProps) {
  const towards = TOWARDS_HOUSE[place];
  const arrow =
    direction === 'none' ? 'none' : direction === 'to_house' ? towards : OPPOSITE[towards];
  return (
    <span
      className={styles.line}
      data-place={place}
      data-color={color}
      data-arrow={arrow}
      data-unknown={watts === null || undefined}
      data-moving={(isMoving && direction !== 'none') || undefined}
      style={{ '--thick': thickness(watts) } as CSSProperties}
      aria-hidden="true"
    >
      <span className={styles.shaft} />
      <span className={styles.head} />
    </span>
  );
}
