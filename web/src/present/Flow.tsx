import { type CSSProperties, memo, type ReactNode } from 'react';
import type { LiveState, Reading } from '../api/client';
import {
  batteryStream,
  batteryText,
  estimateText,
  fillOf,
  gridStream,
  modeText,
  periodText,
  type Stream,
  solarStream,
  storedEnergy,
  thickness,
} from '../energy/streams';
import { formatPercent, formatPower, isFlowing, usedPower, withUnit } from '../format';
import { BatteryIcon, GridIcon, HouseIcon, SunIcon } from '../layout/icons';
import styles from './Flow.module.css';

interface Props {
  /** `null` before the first one. Then everything is in its place, but without values. */
  reading: Reading | null;
  estimate: LiveState['estimate'];
  /** Without movement, estimate and full colours, because the values are not those of the present. */
  isStale: boolean;
}

/**
 * The flow of power as a cross, in the arrangement that the app of the vendor has: the sun above the
 * house, the grid to its left and the battery below.
 *
 * Each number is one that the device has measured. How much of the solar power goes into the battery,
 * for example, is not known, and so the lines all end at the house.
 */
export const Flow = memo(function Flow({ reading, estimate, isStale }: Props) {
  const { pv_power_w, grid_power_w, house_power_w, battery_power_w, soc_percent } =
    reading ?? NOTHING;
  const solar = solarStream(pv_power_w);
  const grid = gridStream(grid_power_w);
  const battery = batteryStream(battery_power_w);
  const used = usedPower(house_power_w);
  const stored = reading && storedEnergy(reading);
  return (
    <div className={styles.flow} data-stale={isStale || undefined}>
      <Mode reading={reading} />
      <Node place="solar" icon={<SunIcon />} stream={solar} watts={pv_power_w} />
      <p className={styles.restraint}>
        {reading?.output_restrained && <span className={styles.mark}>出力抑制中</span>}
      </p>
      <Line place="solar" stream={solar} watts={pv_power_w} isMoving={!isStale} />
      <Node place="grid" icon={<GridIcon />} stream={grid} watts={grid_power_w} />
      <Line place="grid" stream={grid} watts={grid_power_w} isMoving={!isStale} />
      <Node
        place="house"
        icon={<HouseIcon />}
        // Not a line of its own, but what comes out of the others.
        stream={{ label: '家庭', direction: isFlowing(used) ? 'to_house' : 'none' }}
        watts={used}
      />
      <Line place="battery" stream={battery} watts={battery_power_w} isMoving={!isStale} />
      <Node place="battery" icon={<BatteryIcon />} stream={battery} watts={battery_power_w}>
        <span className={styles.level} aria-hidden="true">
          <span className={styles.fill} style={{ transform: `scaleY(${fillOf(soc_percent)})` }} />
        </span>
      </Node>
      <div className={styles.charge}>
        <p className={styles.percent}>
          <span className={styles.what}>残量 </span>
          {formatPercent(soc_percent)}
          {soc_percent !== null && <span className={styles.unit}> %</span>}
          {/* Its place is kept without it, so that nothing moves when it comes or goes. */}
          <span className={styles.stored}>
            {stored && (
              <>
                <span aria-hidden="true">
                  {stored.left} / {withUnit(stored.full, 'kWh')}
                </span>
                <span className={styles.hidden}>
                  、{withUnit(stored.full, 'kWh のうち')} {withUnit(stored.left, 'kWh')}
                </span>
              </>
            )}
          </span>
        </p>
        {reading && <p className={styles.state}>{batteryText(reading)}</p>}
        {!isStale && (
          <p className={styles.estimate}>{reading && estimateText(estimate, reading)}</p>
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
  soc_percent: null,
};

type Place = 'solar' | 'grid' | 'house' | 'battery';

interface NodeProps {
  place: Place;
  icon: ReactNode;
  stream: Stream;
  watts: number | null;
  children?: ReactNode;
}

function Node({ place, icon, stream: { label, direction }, watts, children }: NodeProps) {
  return (
    <p className={styles.node} data-place={place} data-idle={direction === 'none' || undefined}>
      {children}
      <span className={styles.name}>
        {icon}
        {label}
      </span>{' '}
      <span className={styles.power}>
        <span className={styles.number}>{formatPower(watts)}</span>
        {watts !== null && <span className={styles.unit}> kW</span>}
      </span>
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
function Line({ place, stream: { direction }, watts, isMoving }: LineProps) {
  const towards = TOWARDS_HOUSE[place];
  const arrow =
    direction === 'none' ? 'none' : direction === 'to_house' ? towards : OPPOSITE[towards];
  return (
    <span
      className={styles.line}
      data-place={place}
      data-arrow={arrow}
      data-unknown={watts === null || undefined}
      data-moving={(isMoving && direction !== 'none') || undefined}
      style={{ '--thickness': `${thickness(watts)}px` } as CSSProperties}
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
          <span className={styles.hidden}>運転モード </span>
          {mode}
        </p>
      )}
      {schedule && (
        <>
          <p>
            充電 <span>{periodText(schedule.charge_start, schedule.charge_stop)}</span>
          </p>
          <p>
            放電 <span>{periodText(schedule.discharge_start, schedule.discharge_stop)}</span>
          </p>
        </>
      )}
    </div>
  );
}
