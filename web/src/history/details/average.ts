import type { EnergyItem } from '../../api/client';
import { addDays, partsOf } from '../../format';
import { meanOf } from './heat';
import { HOURS, type Hour } from './knownHours';

/** With fewer days, one of them would say more than what is usual. */
export const LEAST_DAYS = 5;

export interface Average {
  /** For each hour of the clock, in Wh. `null` if too few days have it. */
  readonly values: readonly (number | null)[];
  /** From how many days, for the hour that has the most of them. */
  readonly days: number;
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
    days: Math.max(...counts),
  };
}
