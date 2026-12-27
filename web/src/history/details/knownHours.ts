import type { EnergyItem } from '../../api/client';
import { hasEnergy } from '../../energy/columns';
import { limitsOf } from '../../energy/power';
import { offsetIn } from '../../format';
import { type Mark, marksOf } from '../notes';
import type { Days, Limits } from '../period';

const HOUR_MS = 3_600_000;
export const HOURS = 24;
const DAY_MS = HOURS * HOUR_MS;

/**
 * How much is known of an hour: `whole` if its energy is that of all of it and of nothing else. Not if some is
 * missing, or if it has that of a gap before it: then nobody knows how much of it flowed in this hour. `open` if
 * it was not over, and `before` if it was over before the first reading of the home.
 */
export type Known = 'whole' | 'partly' | 'nothing' | 'open' | 'before';

/** An hour of a period, and where it is. */
export interface Hour {
  readonly item: EnergyItem;
  /** Days since the start of the period. */
  readonly day: number;
  /** By the clock at the home, from 0 to 23. */
  readonly hour: number;
  readonly known: Known;
  /** Why it is known in part only. */
  readonly marks: readonly Mark[];
}

/** The hours of a period that have begun, as they were known when they were fetched, at `asked`. */
export function hoursOf(
  days: Days,
  items: readonly EnergyItem[],
  asked: number,
  { first: firstDay }: Pick<Limits, 'first'>,
  timeZone: string,
): Hour[] {
  const isNew = firstDay !== null && days.from <= firstDay;
  const marks = marksOf(items, asked, isNew);
  const first = isNew ? items.findIndex((item) => item.has_data) : 0;
  const clocks = clocksOf(items, timeZone);
  const start = Date.parse(`${days.from}T00:00:00Z`);
  return items.map((item, index) => {
    const clock = (clocks[index] ?? 0) - start;
    const isOver = limitsOf(item).end <= asked;
    const known = () => {
      if (first === -1 || index < first) return 'before';
      if (!isOver) return 'open';
      if (!hasEnergy(item)) return 'nothing';
      return marks[index]?.length === 0 ? 'whole' : 'partly';
    };
    return {
      item,
      day: Math.floor(clock / DAY_MS),
      hour: Math.floor((clock % DAY_MS) / HOUR_MS),
      known: known(),
      marks: marks[index] ?? [],
    };
  });
}

/**
 * What the clocks at the home show at the start of each hour, as if that were UTC. Asking the browser is slow, and
 * a year has 8,760 of them: it is only asked once a day, and for each hour of a day on which that has changed.
 */
function clocksOf(items: readonly EnergyItem[], timeZone: string): number[] {
  const offsetAt = offsetIn(timeZone);
  const starts = items.map(({ start }) => Date.parse(start));
  const clocks: number[] = [];
  for (let from = 0; from < starts.length; from += HOURS) {
    const some = starts.slice(from, from + HOURS);
    const [first = 0, last = 0] = [some[0], some.at(-1)];
    const offset = offsetAt(first);
    const isSame = offsetAt(last) === offset;
    for (const start of some) clocks.push(start + (isSame ? offset : offsetAt(start)));
  }
  return clocks;
}

/** An amount of one hour, `null` if not all of it is known. */
export function amountOf({ item, known }: Hour, of: (item: EnergyItem) => number | null) {
  const value = known === 'whole' ? of(item) : null;
  // What the house uses is calculated, and can be negative by a few Wh.
  return value === null ? null : Math.max(value, 0);
}
