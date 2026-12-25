import type { LiveState } from '../api/client';
import { formatPercent, NONE, withUnit } from '../format';
import type { LiveSnapshot } from '../live/connection';
import { CONNECTIONS } from '../settings/connections';
import { OLD_S } from './condition';

const GRID: Record<NonNullable<LiveState['grid']>, string> = {
  connected: '接続中',
  islanded: '自立運転中',
};

type Found = LiveState['collector']['device'];
/** Where the device has been found, its fault decides. */
const DEVICES: Record<Exclude<Found, 'found'>, string> = {
  unknown: NONE,
  not_found: '応答なし',
  other_device_found: '別の機器を検出',
  several_devices_found: '複数の機器を検出',
};

/**
 * From this age on, a reading and what the server says beside it can both have run out: that is from a full minute, so
 * from up to a minute before the last reading, and goes when it is {@link OLD_S} old.
 */
export const SILENT_S = OLD_S - 60;

/**
 * How the parts of the system are, in a word. What is not known of the present is {@link NONE}. `isSilent` says that
 * the reading is older than {@link SILENT_S}.
 */
export function systemOf(
  live: LiveSnapshot,
  isStale: boolean,
  isSilent = isStale,
): { name: string; value: string }[] {
  const { reading } = live;
  // What the server has said before may not be true any more.
  const state = live.isLost ? null : live.state;
  const { connection, device = 'unknown' } = state?.collector ?? {};
  const grid = isStale ? null : (state?.grid ?? null);
  const health = isStale ? null : (state?.health_percent ?? null);
  // All of them go at once. Otherwise, the device would still be said to be well after the rest is not known any more.
  const isOver = isStale || (isSilent && grid === null && health === null);
  const deviceText = () => {
    if (connection !== 'online') return NONE;
    if (device !== 'found') return DEVICES[device] ?? NONE;
    const fault = isOver ? null : (reading?.value.fault ?? null);
    return fault === null ? NONE : fault ? '異常あり' : '異常なし';
  };
  return [
    { name: 'コレクター', value: connection ? CONNECTIONS[connection] : NONE },
    { name: '蓄電システム', value: deviceText() },
    { name: '電力会社との接続', value: grid === null ? NONE : GRID[grid] },
    { name: '電池の健康度', value: withUnit(formatPercent(health), '%') },
  ];
}
