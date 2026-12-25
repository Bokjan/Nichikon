import { type CSSProperties, memo, type ReactNode } from 'react';
import type { Reading } from '../api/client';
import {
  batteryStream,
  gridStream,
  modeText,
  periodText,
  type Stream,
  solarStream,
  thickness,
} from '../energy/streams';
import { formatPower, isFlowing, sideBySide, usedPower } from '../format';
import { PLACE_ICONS } from '../layout/icons';
import { Badge } from '../ui/Badge';
import ui from '../ui/ui.module.css';
import styles from './Flow.module.css';

interface Props {
  /** `null` before the first one. Then everything is in its place, but without values. */
  reading: Reading | null;
  /** Without movement and full colours, because the values are not those of the present. */
  isStale: boolean;
  /** Where there is room for more. The same object as long as nothing changes in it. */
  large?: Large;
}

/** What a dashboard shows in and around the picture. */
export interface Large {
  /** In the line of the mode. */
  readonly title: ReactNode;
  /** How brightly the sun shines, from 0 to 1. */
  readonly glow: number;
  /** Around the battery. */
  readonly ring: ReactNode;
  /** To the right of each of them. */
  readonly beside: Readonly<Record<'solar' | 'house' | 'battery', ReactNode>>;
}

/**
 * The flow of power as a cross, in the arrangement that the app of the vendor has: the sun above the
 * house, the grid to its left and the battery below.
 *
 * Each number is one that the device has measured. How much of the solar power goes into the battery,
 * for example, is not known, and so the lines all end at the house.
 */
export const Flow = memo(function Flow({ reading, isStale, large }: Props) {
  const { pv_power_w, grid_power_w, house_power_w, battery_power_w } = reading ?? NOTHING;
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
      {large ? (
        <div className={styles.top}>
          {large.title}
          <Mode reading={reading} />
        </div>
      ) : (
        <Mode reading={reading} />
      )}
      <div className={styles.flow}>
        <Node place="solar" stream={solar} watts={pv_power_w}>
          {large && !isStale && solar.direction !== 'none' && (
            <span
              className={styles.glow}
              style={{ '--strength': large.glow } as CSSProperties}
              aria-hidden="true"
            />
          )}
        </Node>
        {large ? (
          <div className={styles.beside} data-place="solar">
            {large.beside.solar}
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
            {large.beside.house}
          </div>
        )}
        <Line place="battery" stream={battery} watts={battery_power_w} isMoving={!isStale} />
        <Node place="battery" stream={battery} watts={battery_power_w}>
          {large && <span className={styles.ring}>{large.ring}</span>}
        </Node>
        {large && (
          <div className={styles.beside} data-place="battery">
            {large.beside.battery}
          </div>
        )}
      </div>
    </div>
  );
});

const NOTHING = {
  pv_power_w: null,
  grid_power_w: null,
  house_power_w: null,
  battery_power_w: null,
};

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

function Mode({ reading }: { reading: Reading | null }) {
  const { operation_mode = null, schedule = null } = reading ?? {};
  const mode = modeText(operation_mode);
  return (
    <div className={styles.mode}>
      {mode && (
        <p className={styles.modeName}>
          <span className={ui.hidden}>運転モード</span> {mode}
        </p>
      )}
      {schedule && (
        <div className={styles.schedule}>
          <p>{sideBySide('充電', periodText(schedule.charge_start, schedule.charge_stop))}</p>
          <p>{sideBySide('放電', periodText(schedule.discharge_start, schedule.discharge_stop))}</p>
        </div>
      )}
    </div>
  );
}
