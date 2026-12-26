import type { LiveState, Reading } from '../api/client';
import type { Key } from '../charts/parts';
import { formatEnergy, isFlowing, withUnit } from '../format';

/** Where power flows on the line between the house and something else. */
export type Direction = 'to_house' | 'from_house' | 'none';

export interface Stream {
  readonly label: string;
  /** Whose colour it has. */
  readonly place: Key['place'];
  readonly direction: Direction;
}

/** The powers before the first reading. */
export const NO_POWERS = {
  pv_power_w: null,
  grid_power_w: null,
  house_power_w: null,
  battery_power_w: null,
};

export function solarStream(watts: number | null): Stream {
  return { label: '太陽光', place: 'solar', direction: isFlowing(watts) ? 'to_house' : 'none' };
}

/** Negative is bought, positive is sold. */
export function gridStream(watts: number | null): Stream {
  if (!isFlowing(watts)) return { label: '系統', place: 'grid', direction: 'none' };
  return watts < 0
    ? { label: '買電', place: 'grid', direction: 'to_house' }
    : { label: '売電', place: 'sold', direction: 'from_house' };
}

/** Positive is charged, negative is discharged. */
export function batteryStream(watts: number | null): Stream {
  if (!isFlowing(watts)) return { label: '蓄電池', place: 'battery', direction: 'none' };
  return watts < 0
    ? { label: '放電', place: 'discharged', direction: 'to_house' }
    : { label: '充電', place: 'battery', direction: 'from_house' };
}

const THINNEST_PX = 2;
const THICKEST_PX = 10;
/** Power from which on a line does not become thicker. */
const THICKEST_FROM_W = 6000;

/** Thickness of a line in pixels. The power decides about it, whatever its direction. */
export function thickness(watts: number | null): number {
  if (!isFlowing(watts)) return THINNEST_PX;
  const part = Math.min(Math.abs(watts) / THICKEST_FROM_W, 1);
  return THINNEST_PX + (THICKEST_PX - THINNEST_PX) * part;
}

const MODES: Record<NonNullable<Reading['operation_mode']>, string> = {
  green: 'グリーンモード',
  selling: '売電モード',
  manual_charging: '蓄電池充電',
  other: 'その他のモード',
};

const SHORT_MODES: typeof MODES = {
  green: 'グリーン',
  selling: '売電',
  manual_charging: '充電',
  other: 'その他',
};

/** The same where there is little room, beside something that says that this is a mode. */
export function modeName(mode: Reading['operation_mode']): string {
  if (mode === null) return '';
  return Object.hasOwn(SHORT_MODES, mode) ? SHORT_MODES[mode] : SHORT_MODES.other;
}

/** The mode in which the device is. A server that is newer than this page can know more of them. */
export function modeText(mode: Reading['operation_mode']): string | null {
  if (mode === null) return null;
  return Object.hasOwn(MODES, mode) ? MODES[mode] : MODES.other;
}

/** 01:00 becomes 1:00, as the app of the vendor writes it. */
export function periodText(start: string, stop: string): string {
  const short = (time: string) => time.replace(/^0(?=\d)/, '');
  return `${short(start)}～${short(stop)}`;
}

/**
 * What the battery is doing. The measured power decides whether it is charged or discharged, as it
 * does for the name of the battery, since the state of the device can lag behind. That only adds what
 * the power cannot say.
 */
export function batteryText({
  operating_state: state,
  battery_power_w: watts,
}: Pick<Reading, 'operating_state' | 'battery_power_w'>): string | null {
  switch (state) {
    case 'test':
      return '試運転中';
    case 'restart':
      return '再起動中';
    case 'capacity_recalculation':
      return '容量の測定中';
  }
  if (watts !== null) {
    if (!isFlowing(watts)) return '待機中';
    return watts > 0 ? '充電中' : '放電中';
  }
  switch (state) {
    case 'rapid_charging':
    case 'charging':
      return '充電中';
    case 'discharging':
      return '放電中';
    case 'standby':
      return '待機中';
    default:
      return null;
  }
}

/**
 * 「約2時間で満充電」
 *
 * `null` if that is not what the battery is doing just now. The server goes by the last 15 minutes,
 * so after a change it would for a while say when a battery will be empty that is being charged.
 */
export function estimateText(
  estimate: LiveState['estimate'],
  reading: Pick<Reading, 'operating_state' | 'battery_power_w'>,
): string | null {
  if (!estimate || !isFlowing(reading.battery_power_w)) return null;
  const { kind, minutes } = estimate;
  if (batteryText(reading) !== (kind === 'full' ? '充電中' : '放電中')) return null;
  return `約${durationText(minutes)}で${kind === 'full' ? '満充電' : '空'}`;
}

function durationText(minutes: number): string {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours === 0) return withUnit(rest, '分');
  // The server rounds to half an hour from one hour on.
  if (rest === 30) return withUnit(hours, '時間半');
  return rest === 0 ? withUnit(hours, '時間') : `${withUnit(hours, '時間')}${withUnit(rest, '分')}`;
}

/** How much of the battery is filled in the picture, from 0 to 1. */
export function fillOf(percent: number | null): number {
  return Math.min(Math.max(percent ?? 0, 0), 100) / 100;
}

/**
 * The energy that the battery can still deliver, and what it could if it were full, in kWh as shown. `null` if
 * one of them is not known, or if the device has no capacity to compare with.
 *
 * Not the percentage of the capacity: the device gives each of them on its own, and they can differ a little.
 */
export function storedEnergy({
  dischargeable_wh: left,
  discharge_capacity_wh: full,
}: Pick<Reading, 'dischargeable_wh' | 'discharge_capacity_wh'>): {
  left: string;
  full: string;
} | null {
  if (left === null || full === null || full <= 0) return null;
  return { left: formatEnergy(Math.min(left, full)), full: formatEnergy(full) };
}
