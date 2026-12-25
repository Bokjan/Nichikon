import { useMemo } from 'react';
import type { EnergyItem, Site } from '../api/client';
import { limitsOf } from '../energy/power';
import type { Part } from '../energy/update';
import { addDays, addMonths } from '../format';
import { lengthInDays, type Side, sideOf } from '../history/compare';
import { hasEnergy } from '../history/notes';
import { type Days, type Period, periodOf } from '../history/period';
import { hasBeginning, type Row, rowsOf } from '../history/rows';
import { useDays } from '../history/usePeriod';

/** So many days have a bar, and today is the last one. */
export const WEEK = 7;

/** What the last days and the month are about, for which one answer is enough. */
export function daysFor(today: string): Days & { month: Period; weekFrom: string } {
  const month = periodOf('month', today);
  const weekFrom = addDays(today, 1 - WEEK);
  const isInMonth = weekFrom >= month.from;
  return { from: isInMonth ? month.from : weekFrom, to: addDays(today, 1), month, weekFrom };
}

/** The last days and the month up to now. */
export interface Recent {
  /** The last days, today last. */
  readonly week: readonly Row[];
  /** `null` before the first record of the home. */
  readonly yesterday: Side | null;
  readonly month: Side | null;
  /** The first day of the month of which something is known. */
  readonly monthFrom: string;
}

/**
 * Makes them of the days that were fetched at `asked`. The totals of today are newer, and the same numbers must not
 * be on the screen with two values: so they take the place of its day.
 */
export function recentOf(
  days: readonly EnergyItem[],
  asked: number,
  totals: Pick<Part<EnergyItem>, 'value' | 'time'>,
  today: string,
  timeZone: string,
): Recent {
  const { from, to, month, weekFrom } = daysFor(today);
  const { value, time } = totals;
  const last = days.at(-1);
  const isNewer = value && time !== null && time > asked && last?.start === value.start;
  const now = isNewer ? time : asked;
  const items = isNewer ? [...days.slice(0, -1), value] : days;

  const rows = rowsOf({ kind: 'month', date: today, from, to }, items, now, null, timeZone);
  const isFirst = hasBeginning(items);
  const first = items.findIndex((item) => item.has_data);
  /** Some of the days as one, up to now and not to the end of today. */
  const side = (start: number, end: number) => {
    const some = items.slice(start, end).map((item) => untilNow(item, now));
    const isBefore = isFirst && first >= end;
    return isBefore ? null : sideOf(some, isFirst && first >= start);
  };
  const [monthAt, weekAt, todayAt] = [month.from, weekFrom, today].map((date) =>
    lengthInDays({ from, to: date }),
  ) as [number, number, number];
  const monthRows = rows.slice(monthAt);
  return {
    week: rows.slice(weekAt),
    yesterday: side(todayAt - 1, todayAt),
    month: side(monthAt, items.length),
    monthFrom: monthRows.find(({ isBefore }) => !isBefore)?.date ?? month.from,
  };
}

/** Of a day that is not over, only what is. Otherwise, its end would be something that is missing. */
function untilNow(item: EnergyItem, now: number): EnergyItem {
  return limitsOf(item).end > now ? { ...item, end: new Date(now).toISOString() } : item;
}

export interface RecentData {
  /** `null` as long as it is not there. */
  readonly value: Recent | null;
  /** From when it is if that is too long ago, and whether it could not be fetched. */
  readonly asOf: number | null;
  readonly hasFailed: boolean;
  /** The same month of the year before. `null` if there is nothing of that, and `undefined` until it is known. */
  readonly lastYear: Side | null | undefined;
}

/**
 * The last days, the month, and that of the year before. Of what is over, nothing changes: these are fetched every
 * ten minutes and with a new day, and today comes with its totals.
 */
export function useRecent(
  site: Site,
  today: string,
  totals: Part<EnergyItem>,
  canFetch: boolean,
): RecentData {
  const days = useMemo(() => daysFor(today), [today]);
  const { value, time, asOf, hasFailed } = useDays(site, days, canFetch);
  const before = useDays(site, periodOf('month', addMonths(days.month.from, -12)), canFetch).value;
  const recent = useMemo(
    () => value && time !== null && recentOf(value, time, totals, today, site.timezone),
    [value, time, totals, today, site.timezone],
  );
  const lastYear = useMemo(() => {
    if (before === null) return undefined;
    const side = sideOf(before, hasBeginning(before));
    return side && hasEnergy(side.energy) ? side : null;
  }, [before]);
  return { value: recent || null, asOf, hasFailed, lastYear };
}
