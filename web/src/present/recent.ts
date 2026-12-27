import { useMemo } from 'react';
import type { EnergyItem, Site } from '../api/client';
import { hasEnergy } from '../energy/columns';
import { limitsOf } from '../energy/power';
import { OLD_MS, type Part } from '../energy/update';
import { addDays, addMonths } from '../format';
import { lengthInDays, type Side, sideOf } from '../history/compare';
import { beginsIn, type Days, type Period, periodOf } from '../history/period';
import { type Row, rowsOf } from '../history/rows';
import { useDays, useExtent } from '../history/usePeriod';
import { useSession } from '../session/context';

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
  /** Up to when all of that is, today included. */
  readonly time: number;
}

/**
 * Makes them of the days that were fetched at `asked`. The totals of today are newer, and the same numbers must not
 * be on the screen with two values: so they take the place of its day. `firstDay` is that of the home.
 */
export function recentOf(
  days: readonly EnergyItem[],
  asked: number,
  totals: Pick<Part<EnergyItem>, 'value' | 'time'>,
  today: string,
  firstDay: string | null,
  timeZone: string,
): Recent {
  const { from, to, month, weekFrom } = daysFor(today);
  const { value, time } = totals;
  const last = days.at(-1);
  const isNewer = value && time !== null && time > asked && last?.start === value.start;
  const now = isNewer ? time : asked;
  const items = isNewer ? [...days.slice(0, -1), value] : days;

  const rows = rowsOf({ kind: 'month', date: today, from, to }, items, now, firstDay, timeZone);
  const indexOf = (date: string) => lengthInDays({ from, to: date });
  /** Some of the days as one, up to now and not to the end of today. */
  const side = (some: Days) => {
    if (firstDay !== null && firstDay >= some.to) return null;
    const within = items.slice(indexOf(some.from), indexOf(some.to));
    return sideOf(
      within.map((item) => untilNow(item, now)),
      beginsIn(some, firstDay),
    );
  };
  const monthRows = rows.slice(indexOf(month.from));
  return {
    week: rows.slice(indexOf(weekFrom)),
    yesterday: side({ from: addDays(today, -1), to: today }),
    month: side({ from: month.from, to }),
    monthFrom: monthRows.find(({ isBefore }) => !isBefore)?.date ?? month.from,
    time: now,
  };
}

/** Of a day that is not over, only what is. Otherwise, its end would be something that is missing. */
function untilNow(item: EnergyItem, now: number): EnergyItem {
  return limitsOf(item).end > now ? { ...item, end: new Date(now).toISOString() } : item;
}

export interface RecentData {
  /** `null` as long as it is not there. */
  readonly value: Recent | null;
  /** Up to when today is in it if that is too long ago, and whether it could not be fetched. */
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
  firstDay: string | null,
  totals: Part<EnergyItem>,
  canFetch: boolean,
): RecentData {
  const { clock } = useSession();
  const days = useMemo(() => daysFor(today), [today]);
  const { value, time, hasFailed } = useDays(site, days, canFetch);
  const yearAgo = useMemo(() => periodOf('month', addMonths(days.month.from, -12)), [days]);
  const before = useDays(site, yearAgo, canFetch).value;
  const recent = useMemo(
    () => value && time !== null && recentOf(value, time, totals, today, firstDay, site.timezone),
    [value, time, totals, today, firstDay, site.timezone],
  );
  const lastYear = useMemo(() => {
    if (before === null) return undefined;
    const side = sideOf(before, beginsIn(yearAgo, firstDay));
    return side && hasEnergy(side.energy) ? side : null;
  }, [before, yearAgo, firstDay]);
  // Today is only as new as its totals. What is over does not become old.
  const asOf = recent && clock.now() - recent.time >= OLD_MS ? recent.time : null;
  // The same until something changes, so that a new reading does not draw the cards.
  return useMemo(
    () => ({ value: recent || null, asOf, hasFailed, lastYear }),
    [recent, asOf, hasFailed, lastYear],
  );
}

/**
 * The first day of the home with data. Without any, that can only be today. `null` until it is known.
 */
export function useFirstDay(site: Site, today: string, canFetch: boolean): string | null {
  const extent = useExtent(site, canFetch);
  return extent && (extent.first_day ?? today);
}
