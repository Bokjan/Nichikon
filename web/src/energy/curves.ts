import type { Power } from '../api/client';
import type { Meaning } from '../charts/meaning';
import type { Row } from '../charts/parts';
import { formatPercent, formatPower, usedPower, withUnit } from '../format';
import { isAveraged } from './power';
import { batteryStream, gridStream } from './streams';

/**
 * What the values of the power and of the charge stand for. Those of a minute are drawn as if both were
 * readings at its start. The power is mostly an average, but nobody could see the half of a minute.
 */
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

/** From here on, the highest power within a minute is worth mentioning beside its average. */
const LEAST_EXCESS_W = 200;
const LEAST_EXCESS = 0.1;

/**
 * The highest power within a minute if it is clearly higher than the average, as when a kettle was on
 * for a part of it. What goes up and down all the time is not. Nor is it said of longer averages, of
 * which it is nearly always true.
 */
function mostAt(power: Power, average: number | null, most: number | null): string | undefined {
  if (isAveraged(power) || average === null || most === null) return undefined;
  const excess = most - average;
  const isClear = excess >= LEAST_EXCESS_W && excess >= average * LEAST_EXCESS;
  return isClear ? `最大 ${withUnit(formatPower(most), 'kW')}` : undefined;
}

/**
 * What was measured at a step, in words. What the house uses is calculated, and never shown as less
 * than nothing. `hasExchange` adds what went to and from the grid and the battery.
 */
export function rowsAt(power: Power, index: number, hasExchange = false): Row[] {
  const at = (values: readonly (number | null)[]) => values[index] ?? null;
  const inWords = (watts: number | null) => withUnit(formatPower(watts), 'kW');
  const [solar, house] = [at(power.pv_power_w), usedPower(at(power.house_power_w))];
  const [grid, battery] = [at(power.grid_power_w), at(power.battery_power_w)];
  const exchange: Row[] = [
    { place: 'grid', name: gridStream(grid).label, value: inWords(grid) },
    { place: 'battery', name: batteryStream(battery).label, value: inWords(battery) },
  ];
  return [
    {
      place: 'solar',
      name: '発電',
      value: inWords(solar),
      most: mostAt(power, solar, at(power.pv_power_max_w)),
    },
    {
      place: 'house',
      name: '消費',
      value: inWords(house),
      most: mostAt(power, house, at(power.house_power_max_w)),
    },
    ...(hasExchange ? exchange : []),
    {
      place: 'battery',
      name: '残量',
      value: withUnit(formatPercent(at(power.soc_percent)), '%'),
    },
  ];
}
