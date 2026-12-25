import type { LiveState } from '../api/client';
import { formatPercent, NONE, withUnit } from '../format';
import type { LiveSnapshot } from '../live/connection';
import { CONNECTIONS } from '../settings/connections';

const GRID: Record<NonNullable<LiveState['grid']>, string> = {
  connected: '連系中',
  islanded: '自立運転中',
};

type Found = LiveState['collector']['device'];
/** Where the device has been found, its fault decides. */
const DEVICES: Record<Exclude<Found, 'found'>, string> = {
  unknown: NONE,
  not_found: '応答なし',
  other_device_found: '別の機器',
  several_devices_found: '複数の機器',
};

/** How the parts of the system are, in a word. What is not known of the present is {@link NONE}. */
export function systemOf(live: LiveSnapshot, isStale: boolean): { name: string; value: string }[] {
  const { reading } = live;
  // What the server has said before may not be true any more.
  const state = live.isLost ? null : live.state;
  const { connection, device = 'unknown' } = state?.collector ?? {};
  const deviceText = () => {
    if (connection !== 'online') return NONE;
    if (device !== 'found') return DEVICES[device] ?? NONE;
    const fault = isStale ? null : (reading?.value.fault ?? null);
    return fault === null ? NONE : fault ? '異常あり' : '正常';
  };
  const grid = isStale ? null : (state?.grid ?? null);
  return [
    { name: 'コレクター', value: connection ? CONNECTIONS[connection] : NONE },
    { name: '蓄電システム', value: deviceText() },
    { name: '系統', value: grid === null ? NONE : GRID[grid] },
    {
      name: '電池の健康度',
      value: withUnit(formatPercent(isStale ? null : (state?.health_percent ?? null)), '%'),
    },
  ];
}
