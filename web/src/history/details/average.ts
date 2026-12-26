import type { EnergyItem } from '../../api/client';
import { addDays, formatEnergy, partsOf } from '../../format';
import { meanOf } from './heat';
import { HOURS, type Hour } from './knownHours';

/** With fewer days, one of them would say more than what is usual. A week never has as many on its weekend. */
export const LEAST_DAYS = 5;

export interface Average {
  /** For each hour of the clock, in Wh. `null` if too few days have it. */
  readonly values: readonly (number | null)[];
  /** From how many days, for the hours that have the fewest and the most of them. */
  readonly fewest: number;
  readonly most: number;
}

/** Whether there is any hour to show, and whether all of them are there. */
export const isStarted = ({ most }: Average) => most >= LEAST_DAYS;
export const isComplete = ({ fewest }: Average) => fewest >= LEAST_DAYS;

/** With more hours that have the same, none of them stands out. */
const MOST_ALIKE = 3;

/**
 * The hours of the clock at which there usually is the most, as it is shown: a difference that nobody can see is
 * none. `null` if nothing stands out, or as long as one hour is not known, since that could be the one.
 */
export function highestOf(average: Average): { hours: number[]; value: number } | null {
  if (!isComplete(average)) return null;
  const values = average.values.map((value) => value ?? 0);
  const value = Math.max(...values);
  const shown = formatEnergy(value);
  const hours = values.flatMap((other, hour) => (formatEnergy(other) === shown ? [hour] : []));
  // If there was nothing at all, they are all the same as well.
  return hours.length > MOST_ALIKE ? null : { hours, value };
}

/** Saturdays and Sundays. Nothing here knows the public holidays, so they are among the other days. */
export function isWeekend(from: string, day: number): boolean {
  const { weekday } = partsOf(addDays(from, day));
  return weekday === 0 || weekday === 6;
}

/** What is usual at each hour of the clock, of the days that are meant. */
export function averageOf(
  places: readonly (readonly Hour[])[],
  of: (item: EnergyItem) => number | null,
  isMeant: (day: number) => boolean,
): Average {
  const [sums, counts] = [new Array<number>(HOURS).fill(0), new Array<number>(HOURS).fill(0)];
  for (let day = 0; day * HOURS < places.length; day++) {
    if (!isMeant(day)) continue;
    for (let hour = 0; hour < HOURS; hour++) {
      const value = meanOf(places[day * HOURS + hour] ?? [], of);
      if (value === null) continue;
      sums[hour] = (sums[hour] ?? 0) + value;
      counts[hour] = (counts[hour] ?? 0) + 1;
    }
  }
  return {
    values: sums.map((sum, hour) => {
      const count = counts[hour] ?? 0;
      return count < LEAST_DAYS ? null : sum / count;
    }),
    fewest: Math.min(...counts),
    most: Math.max(...counts),
  };
}
