import { useMemo } from 'react';
import type { EnergyItem, Periods, Site, Summary } from '../../api/client';
import { hasEnergy } from '../../energy/columns';
import type { Part } from '../../energy/update';
import { useSession } from '../../session/context';
import { otherOf } from '../compare';
import { type Limits, type Period, periodOf } from '../period';
import { EVENTS, HOURS, ITEMS, isThere, SUMMARY, usePart, useRenewal } from '../usePeriod';
import { newReports } from './reportPeriod';

/** Another period beside that of the report, by its days. */
export interface OtherData {
  readonly period: Period;
  readonly days: Part<EnergyItem[]>;
}

/** Everything that the report of a month or a year is made of. */
export interface ReportData {
  readonly period: Period;
  readonly summary: Part<Summary>;
  /** The days of a month, or the months of a year. */
  readonly items: Part<EnergyItem[]>;
  /** The days of either. */
  readonly days: Part<EnergyItem[]>;
  /** `null` for a year, which shows nothing by the hour. */
  readonly hours: Part<EnergyItem[]> | null;
  readonly events: Part<Periods>;
  /** The month before. `null` for a year, and before the first record. */
  readonly previous: OtherData | null;
  /** The same month of the year before, or the year before. `null` before the first record. */
  readonly yearAgo: OtherData | null;
  /**
   * The state of the battery from a year ago up to now: by months, or by years. The first one is that of
   * `yearAgo`, and all of them tell whether it is still the same battery.
   */
  readonly battery: Part<EnergyItem[]> | null;
  /** Whether each of them is there or has failed. */
  readonly isSettled: boolean;
}

export interface ReportState {
  readonly data: ReportData;
  /** Why the server does not answer, if it does not. It is asked again and again. */
  readonly failure: unknown;
  /** The home is not there any more, or not for this user. */
  readonly isMissing: boolean;
}

/**
 * Fetches a report. It only consists of what is over, so all of it is fetched once. What has failed is tried again.
 * The parts that the history shows as well are the same for both.
 *
 * `canFetch` is false while nobody is looking, and as long as it is not known what there is.
 */
export function useReport(
  site: Site,
  period: Period,
  { first }: Pick<Limits, 'first'>,
  canFetch: boolean,
): ReportState {
  const { clock } = useSession();
  const isMonth = period.kind === 'month';
  const [previous, yearAgo] = useMemo(() => {
    const other = (compare: 'previous' | 'year') => {
      const other = otherOf(period, compare);
      return other && (first === null || first < other.to) ? other : null;
    };
    return [isMonth ? other('previous') : null, other('year')];
  }, [period, isMonth, first]);
  const course = useMemo(
    () => (yearAgo ? { from: yearAgo.from, to: period.to } : period),
    [yearAgo, period],
  );

  const summary = usePart(SUMMARY, site, period, canFetch);
  const items = usePart(ITEMS, site, period, canFetch, period.kind);
  const days = usePart(ITEMS, site, period, canFetch, 'month');
  const hours = usePart(HOURS, site, period, canFetch && isMonth, 'day');
  const events = usePart(EVENTS, site, period, canFetch);
  const before = usePart(ITEMS, site, previous ?? period, canFetch && previous !== null, 'month');
  const ago = usePart(ITEMS, site, yearAgo ?? period, canFetch && yearAgo !== null, 'month');
  const unit = isMonth ? 'year' : 'all';
  const battery = usePart(ITEMS, site, course, canFetch && yearAgo !== null, unit);
  const needed = [summary, items, days];
  const all = [
    ...needed,
    events,
    ...(isMonth ? [hours] : []),
    ...(previous ? [before] : []),
    ...(yearAgo ? [ago, battery] : []),
  ];
  useRenewal(canFetch, clock, all);
  const isSettled = all.every(isThere);
  const data = useMemo(
    (): ReportData => ({
      period,
      summary: summary.part,
      items: items.part,
      days: days.part,
      hours: isMonth ? hours.part : null,
      events: events.part,
      previous: previous && { period: previous, days: before.part },
      yearAgo: yearAgo && { period: yearAgo, days: ago.part },
      battery: yearAgo ? battery.part : null,
      isSettled,
    }),
    [
      period,
      isMonth,
      previous,
      yearAgo,
      isSettled,
      summary.part,
      items.part,
      days.part,
      hours.part,
      events.part,
      before.part,
      ago.part,
      battery.part,
    ],
  );
  return {
    data,
    failure: needed.find(({ failure }) => failure !== null)?.failure ?? null,
    isMissing: needed.some(({ isMissing }) => isMissing),
  };
}

/**
 * The reports that 「現在」 speaks of in the first week of a month. Only of what has been measured, which is known from
 * a single row for each. `null` as long as it is not known whether there are any.
 */
export function useNewReports(
  site: Site,
  today: string | null,
  canFetch: boolean,
): readonly Period[] | null {
  const { clock } = useSession();
  const [month, year] = useMemo(() => (today === null ? [] : newReports(today)), [today]);
  const none = periodOf('month', today ?? '2000-01-01');
  const ofMonth = usePart(ITEMS, site, month ?? none, canFetch && month !== undefined, 'year');
  const ofYear = usePart(ITEMS, site, year ?? none, canFetch && year !== undefined, 'all');
  useRenewal(canFetch, clock, [...(month ? [ofMonth] : []), ...(year ? [ofYear] : [])]);
  if (month && !isThere(ofMonth)) return null;
  const isKnown = ({ part }: typeof ofMonth) => part.value?.some(hasEnergy) === true;
  return [
    ...(month && isKnown(ofMonth) ? [month] : []),
    ...(year && isKnown(ofYear) ? [year] : []),
  ];
}
