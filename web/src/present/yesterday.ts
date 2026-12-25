import { useMemo } from 'react';
import type { EnergyItem, Site } from '../api/client';
import type { Part } from '../energy/update';
import { addDays } from '../format';
import { compareSides, type Difference, sameHours, sideOf } from '../history/compare';
import { periodOf } from '../history/period';
import { hasBeginning } from '../history/rows';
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
  timeZone: string,
): Versus | null {
  if (here.value === null || here.time === null || there.value === null) {
    const hasFailed = here.hasFailed || there.hasFailed;
    const note = '昨日と比べる値を取得できません。自動でもう一度試します。';
    return hasFailed ? { ...NOTHING, notes: [note] } : NOTHING;
  }
  const isKnown = (items: readonly EnergyItem[]) => items.some((item) => item.has_data);
  // Of a new home there may be nothing of today either, for a minute.
  if (!isKnown(there.value) && (hasBeginning(here.value) || !isKnown(here.value))) return null;
  const same = sameHours(here.value, there.value, here.time, timeZone);
  if (!same) return NOTHING;
  const { rows, notes } = compareSides(
    {
      here: sideOf(same.here, hasBeginning(same.here)),
      there: sideOf(same.there, hasBeginning(same.there)),
    },
    { here: `今日（${same.text}）`, there: `昨日（${same.text}）` },
  );
  return { differences: new Map(rows.map((row) => [row.name, row])), hours: same.text, notes };
}

/** The same for a home, renewed when another hour is over. */
export function useYesterday(site: Site, today: string, canFetch: boolean): Versus | null {
  const here = useHours(site, periodOf('day', today), canFetch);
  const there = useHours(site, periodOf('day', addDays(today, -1)), canFetch);
  return useMemo(() => versus(here, there, site.timezone), [here, there, site.timezone]);
}
