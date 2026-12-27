import type { Power } from '../api/client';
import type { Meaning } from '../charts/meaning';
import type { Series } from '../charts/option';
import type { Key, Row } from '../charts/parts';
import { formatEnergy, formatPercent, formatPower, usedPower, withUnit } from '../format';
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

/** In kW, of what goes both ways, see {@link BOTH_WAYS}. */
export function inSignedKw(values: readonly (number | null)[]): (number | null)[] {
  return values.map((value) => value && value / 1000);
}

/**
 * What goes both ways, on the two sides of 0: how its charts name and colour it, for lines and for bars. What
 * comes in is above, and what goes out below. `of` has the values for a line, in W. Everywhere else, what is
 * sold is positive, so nothing but this turns the sign.
 */
export const BOTH_WAYS = {
  grid: {
    keys: [
      { place: 'grid', name: '上が買電', side: 'up' },
      { place: 'sold', name: '下が売電', side: 'down' },
    ],
    colors: { color: '--grid', below: '--sold' },
    // Not of 0, which would get a sign.
    of: ({ grid_power_w }) => grid_power_w.map((watts) => watts && -watts),
  },
  battery: {
    keys: [
      { place: 'battery', name: '上が充電', side: 'up' },
      { place: 'discharged', name: '下が放電', side: 'down' },
    ],
    colors: { color: '--battery', below: '--discharged' },
    of: ({ battery_power_w }) => battery_power_w,
  },
} as const satisfies Record<
  string,
  {
    keys: readonly Key[];
    colors: Pick<Series, 'color' | 'above' | 'below'>;
    of: (power: Power) => readonly (number | null)[];
  }
>;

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
  return isClear ? formatPower(most) : undefined;
}

/**
 * What was measured at a step, in words. What the house uses is calculated, and never shown as less
 * than nothing.
 */
export function rowsAt(power: Power, index: number): Row[] {
  const at = (values: readonly (number | null)[]) => values[index] ?? null;
  const inWords = (watts: number | null) => withUnit(formatPower(watts), 'kW');
  const [solar, house] = [at(power.pv_power_w), usedPower(at(power.house_power_w))];
  const [grid, battery] = [at(power.grid_power_w), at(power.battery_power_w)];
  const [exchange, storage] = [gridStream(grid), batteryStream(battery)];
  const left = at(power.dischargeable_wh);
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
    { place: exchange.place, name: exchange.label, value: inWords(grid) },
    { place: storage.place, name: storage.label, value: inWords(battery) },
    {
      place: 'battery',
      name: '残量',
      value: withUnit(formatPercent(at(power.soc_percent)), '%'),
      also: left === null ? undefined : withUnit(formatEnergy(left), 'kWh'),
    },
  ];
}
