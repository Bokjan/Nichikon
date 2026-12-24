import type { Power } from '../api/client';
import type { Meaning } from '../charts/option';
import type { Row } from '../charts/Stack';
import { formatPercent, formatPower, usedPower, withUnit } from '../format';
import { isAveraged } from './power';
import { batteryStream, gridStream } from './streams';

/** What the values of the power and of the charge stand for. Of a minute, both are single readings. */
export function meaningsOf(power: Power): { power: Meaning; charge: Meaning } {
  return isAveraged(power)
    ? { power: 'average', charge: 'end' }
    : { power: 'moment', charge: 'moment' };
}

/** In kW and not less than 0, for the axis of a chart that begins there. */
export function inKw(values: readonly (number | null)[]): (number | null)[] {
  return values.map((value) => value && Math.max(value, 0) / 1000);
}

/** In kW, of what goes both ways. */
export function inSignedKw(values: readonly (number | null)[]): (number | null)[] {
  return values.map((value) => value && value / 1000);
}

/**
 * What was measured at a step, in words. What the house uses is calculated, and never shown as less
 * than nothing. `hasExchange` adds what went to and from the grid and the battery.
 */
export function rowsAt(power: Power, index: number, hasExchange = false): Row[] {
  const at = (values: readonly (number | null)[]) => values[index] ?? null;
  const inWords = (watts: number | null) => withUnit(formatPower(watts), 'kW');
  const [grid, battery] = [at(power.grid_power_w), at(power.battery_power_w)];
  const exchange: Row[] = [
    { place: 'grid', name: gridStream(grid).label, value: inWords(grid) },
    { place: 'battery', name: batteryStream(battery).label, value: inWords(battery) },
  ];
  return [
    { place: 'solar', name: '発電', value: inWords(at(power.pv_power_w)) },
    { place: 'house', name: '消費', value: inWords(usedPower(at(power.house_power_w))) },
    ...(hasExchange ? exchange : []),
    {
      place: 'battery',
      name: '残量',
      value: withUnit(formatPercent(at(power.soc_percent)), '%'),
    },
  ];
}
