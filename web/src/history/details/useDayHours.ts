import { useMemo } from 'react';
import type { EnergyItem, Site } from '../../api/client';
import type { Part } from '../../energy/update';
import { startOf } from '../../format';
import { lengthInDays } from '../compare';
import type { Limits, Period } from '../period';
import { placesOf } from './heat';
import { type Hour, hoursOf } from './knownHours';

/** The hours of a period by day and by the clock, or why they are not there. */
export interface DayHours {
  /** `null` as long as they are not there. */
  readonly places: readonly (readonly Hour[])[] | null;
  readonly hasFailed: boolean;
  /** Whether there are no more to come. */
  readonly isOver: boolean;
  /** From when they are, if they are old. */
  readonly asOf: number | null;
}

/** For everything that is made of hours, once. */
export function useDayHours(
  period: Period,
  { value, time, hasFailed, asOf }: Part<EnergyItem[]>,
  { first }: Limits,
  { timezone }: Site,
): DayHours {
  return useMemo(() => {
    if (value === null || time === null) return { places: null, isOver: false, hasFailed, asOf };
    const hours = hoursOf(period, value, time, { first }, timezone);
    const isOver = startOf(period.to, timezone) <= time;
    return { places: placesOf(hours, lengthInDays(period)), isOver, hasFailed, asOf };
  }, [period, value, time, hasFailed, asOf, first, timezone]);
}
