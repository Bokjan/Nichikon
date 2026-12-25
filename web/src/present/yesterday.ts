import { useMemo } from 'react';
import type { EnergyItem, Site } from '../api/client';
import type { Part } from '../energy/update';
import { addDays } from '../format';
import { compareSides, type Difference, sameHours, sideOf } from '../history/compare';
import { beginsIn, periodOf } from '../history/period';
import { useHours } from '../history/usePeriod';

/** How much more or less today has than yesterday. */
export interface Versus {
  /** By the name of the amount. `null` as long as nothing can be compared. */
  readonly differences: ReadonlyMap<string, Difference> | null;
  /** Which hours are compared: 「0時～13時」. */
  readonly hours: string | null;
  /** Why there is no difference where there is none. */
  readonly notes: readonly string[];
}

const NOTHING: Versus = { differences: null, hours: null, notes: [] };

/**
 * Compares the hours that are over with the same ones of yesterday, by the rules of the history. `null` if there is
 * no yesterday, because the home is new.
 */
export function versus(
  here: Pick<Part<EnergyItem[]>, 'value' | 'time' | 'hasFailed'>,
  there: Pick<Part<EnergyItem[]>, 'value' | 'hasFailed'>,
  firstDay: string | null,
  today: string,
  timeZone: string,
): Versus | null {
  // There is no yesterday on the first day of a home.
  if (firstDay !== null && firstDay >= today) return null;
  if (here.value === null || here.time === null || there.value === null) {
    const hasFailed = here.hasFailed || there.hasFailed;
    const note = '昨日と比べる値を取得できません。自動でもう一度試します。';
    return hasFailed ? { ...NOTHING, notes: [note] } : NOTHING;
  }
  // Without any reading yesterday, that may be the reason, and only the first day tells.
  if (firstDay === null && !there.value.some((item) => item.has_data)) return NOTHING;
  const same = sameHours(here.value, there.value, here.time, timeZone);
  if (!same) return NOTHING;
  const { rows, notes } = compareSides(
    {
      here: sideOf(same.here, false),
      there: sideOf(same.there, beginsIn(periodOf('day', addDays(today, -1)), firstDay)),
    },
    { here: `今日（${same.text}）`, there: `昨日（${same.text}）` },
  );
  return { differences: new Map(rows.map((row) => [row.name, row])), hours: same.text, notes };
}

/** The same for a home, renewed when another hour is over. */
export function useYesterday(
  site: Site,
  today: string,
  firstDay: string | null,
  canFetch: boolean,
): Versus | null {
  const here = useHours(site, periodOf('day', today), canFetch);
  const there = useHours(site, periodOf('day', addDays(today, -1)), canFetch);
  return useMemo(
    () => versus(here, there, firstDay, today, site.timezone),
    [here, there, firstDay, today, site.timezone],
  );
}
