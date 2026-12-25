import { useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo, useRef } from 'react';
import type { EnergyItem, Extent, Periods, Power, Site, Summary } from '../api/client';
import { take } from '../api/client';
import { isNotFound, isTemporary } from '../api/errors';
import { patientDelay } from '../energy/today';
import { type Fetched, OLD_MS, type Part, useUpdates } from '../energy/update';
import { startOf } from '../format';
import { elapsedSince, now, type ServerClock } from '../live/clock';
import { useSession } from '../session/context';
import type { Session } from '../session/session';
import { type Common, type Compare, commonOf, offered, otherOf } from './compare';
import { type Days, isSame, KINDS, type Kind, type Limits, type Period } from './period';

const MINUTE_MS = 60_000;
const DAY_MS = 24 * 60 * MINUTE_MS;
/** So long after its end, the server has the last readings of a period and has added them up. */
const SETTLED_AFTER_MS = 2 * MINUTE_MS;
/**
 * A collector that was without a connection sends what it has kept, up to 7 days later. Before that,
 * a period is asked for again when somebody comes back to it, and after that, never.
 */
export const FINAL_AFTER_DAYS = 8;
const FINAL_AFTER_MS = FINAL_AFTER_DAYS * DAY_MS;
const RECENT_FOR_MS = 5 * MINUTE_MS;
/** Going back and forth between some days does not need the server. */
const KEEP_MS = 30 * MINUTE_MS;

export interface PeriodData {
  readonly period: Period;
  /** `null` for a kind of period that does not show it. */
  readonly power: Part<Power> | null;
  readonly summary: Part<Summary>;
  /** By hour, day, month or year, as the rows of the table. */
  readonly items: Part<EnergyItem[]>;
  /** When something was different from usual. `null` for a kind of period that is too long for it. */
  readonly events: Part<Periods> | null;
  /** What it is compared with, if that was chosen. */
  readonly comparison: ComparisonData | null;
  /** Whether each of them is there or has failed. */
  readonly isSettled: boolean;
}

/**
 * Whether the charts have room for another period, also while its values are not there. Also if it is the same one:
 * that is only on the way past it, and nothing should move there.
 */
export function hasRoom(comparison: ComparisonData | null): boolean {
  return comparison !== null && comparison.other !== null && !comparison.isBefore;
}

/** The other period if there is one to show beside this one. */
export const otherIn = (comparison: ComparisonData | null): Period | null =>
  comparison !== null && hasRoom(comparison) && !comparison.isSame ? comparison.other : null;

/**
 * Whether the comparison has the totals of all of the period, which then do not have to be there twice. As long
 * as one of the two is not over, it has only a part of them.
 */
export function comparesAll(data: PeriodData): boolean {
  const common = data.comparison?.common;
  return hasRoom(data.comparison) && common?.by === 'days' && common.isWhole;
}

/** Another period beside the one on the screen. */
export interface ComparisonData {
  readonly compare: Compare;
  /** `null` if there is no such day. */
  readonly other: Period | null;
  /** Whether that was before the first record. Then, nothing is fetched. */
  readonly isBefore: boolean;
  /** Whether it is the period itself. Then, nothing is compared or fetched. */
  readonly isSame: boolean;
  /** Which part of both is compared. `null` as long as there is none that is over. */
  readonly common: Common | null;
  /** The same as those of the period: for its charts, and by hour, day or month. */
  readonly power: Part<Power> | null;
  readonly items: Part<EnergyItem[]> | null;
  /** The days of what is compared in a year. Its months do not tell where in them something was missing. */
  readonly days: { readonly here: Part<EnergyItem[]>; readonly there: Part<EnergyItem[]> } | null;
}

export interface PeriodState {
  readonly data: PeriodData;
  /** Why the server does not answer, if it does not. It is asked again and again. */
  readonly failure: unknown;
  /** The home is not there any more, or not for this user. */
  readonly isMissing: boolean;
}

/**
 * What was measured in a period. As long as that is not over, there is something new each minute.
 * What has failed is also tried again each minute, and more often if the server cannot be reached.
 *
 * `canFetch` is false while nobody is looking, and for a period that has not begun.
 */
export function usePeriod(
  site: Site,
  period: Period,
  compare: Compare | null,
  limits: Limits,
  canFetch: boolean,
): PeriodState {
  const { clock } = useSession();
  const { hasPower, hasEvents } = KINDS[period.kind];
  const power = usePart(POWER, site, period, canFetch && hasPower);
  const summary = usePart(SUMMARY, site, period, canFetch);
  const items = usePart(ITEMS, site, period, canFetch, period.kind);
  const events = usePart(EVENTS, site, period, canFetch && hasEvents);
  const { comparison, isSettled: isComparisonSettled } = useComparison(
    site,
    period,
    compare,
    limits,
    canFetch,
  );

  const parts = [...(hasPower ? [power] : []), summary, items];
  const all = hasEvents ? [...parts, events] : parts;
  useRenewal(canFetch, clock, all);
  const isSettled = all.every(isThere) && isComparisonSettled;
  const data = useMemo(
    (): PeriodData => ({
      period,
      power: hasPower ? power.part : null,
      summary: summary.part,
      items: items.part,
      events: hasEvents ? events.part : null,
      comparison,
      isSettled,
    }),
    [
      period,
      hasPower,
      hasEvents,
      power.part,
      summary.part,
      items.part,
      events.part,
      comparison,
      isSettled,
    ],
  );
  return {
    data,
    failure: parts.find(({ failure }) => failure !== null)?.failure ?? null,
    isMissing: parts.some(({ isMissing }) => isMissing),
  };
}

export const isThere = ({ part }: Fetching) => part.value !== null || part.hasFailed;

/**
 * The same of another period. It is only an addition: whether it is there or not, the period itself is
 * shown.
 */
function useComparison(
  site: Site,
  period: Period,
  compare: Compare | null,
  { first, today }: Limits,
  canFetch: boolean,
): { comparison: ComparisonData | null; isSettled: boolean } {
  const { clock } = useSession();
  const { kind } = period;
  const chosen = offered(kind, compare);
  const other = useMemo(() => chosen && otherOf(period, chosen), [period, chosen]);
  const isBefore = other !== null && first !== null && other.to <= first;
  const isItself = other !== null && isSame(period, other);
  const isWanted = other !== null && !isBefore && !isItself;
  const common = useMemo(
    () => (other ? commonOf(period, other, today) : null),
    [period, other, today],
  );
  const { hasPower } = KINDS[kind];
  const days = kind === 'year' && common?.by === 'days' ? common : null;
  const wants = { power: isWanted && hasPower, days: isWanted && days !== null };
  // What is wanted stays so while nobody is looking: what has arrived is still there on return.
  const power = usePart(POWER, site, other ?? period, canFetch && wants.power);
  const items = usePart(ITEMS, site, other ?? period, canFetch && isWanted, kind);
  const here = usePart(ITEMS, site, days?.here ?? period, canFetch && wants.days, 'month');
  const there = usePart(ITEMS, site, days?.there ?? period, canFetch && wants.days, 'month');
  const wanted = [
    ...(wants.power ? [power] : []),
    ...(isWanted ? [items] : []),
    ...(wants.days ? [here, there] : []),
  ];
  useRenewal(canFetch, clock, wanted);
  const comparison = useMemo(
    (): ComparisonData | null =>
      chosen && {
        ...{ compare: chosen, other, isBefore, isSame: isItself, common },
        power: wants.power ? power.part : null,
        items: isWanted ? items.part : null,
        days: wants.days ? { here: here.part, there: there.part } : null,
      },
    [
      chosen,
      other,
      isBefore,
      isItself,
      common,
      isWanted,
      wants.power,
      wants.days,
      power.part,
      items.part,
      here.part,
      there.part,
    ],
  );
  return { comparison, isSettled: wanted.every(isThere) };
}

/** What {@link usePart} says about something that is fetched. */
interface Fetching {
  readonly part: Part<unknown>;
  readonly isOpen: boolean;
  /** Whether there may be something new by now. */
  readonly isDue: () => boolean;
  readonly refetch: (options: { cancelRefetch: boolean }) => unknown;
}

/** Asks again each minute for those that are not over or have not arrived. */
export function useRenewal(
  canFetch: boolean,
  clock: ServerClock,
  parts: readonly Fetching[],
): void {
  const latest = useRef(parts);
  useEffect(() => {
    latest.current = parts;
  });
  const update = useCallback(() => {
    for (const { isOpen, isDue, refetch } of latest.current) {
      // One that is still under way is as good as a new one.
      if (isOpen && isDue()) void refetch({ cancelRefetch: false });
    }
  }, []);
  useUpdates(canFetch && parts.some(({ isOpen }) => isOpen), clock, update);
}

/** How a part is fetched. */
interface Source<T> {
  readonly name: string;
  readonly fetch: (session: Session, site: Site, days: Days, kind: Kind) => Promise<T>;
  /** Until when there will be something new. */
  readonly endOf: (value: T) => string | number | undefined;
  /** When there is something new after this, which was fetched at `time`, if that is not each minute. */
  readonly nextAt?: (value: T, time: number) => number;
}

const POWER: Source<Power> = {
  name: 'power',
  fetch: ({ api }, { id }, { from, to }) =>
    take(api.GET('/api/v1/sites/{id}/power', { params: { path: { id }, query: { from, to } } })),
  endOf: (power) => power.end,
};

export const SUMMARY: Source<Summary> = {
  name: 'summary',
  fetch: ({ api }, { id }, { from, to }) =>
    take(api.GET('/api/v1/sites/{id}/summary', { params: { path: { id }, query: { from, to } } })),
  endOf: (summary) => summary.energy.end,
};

export const ITEMS: Source<EnergyItem[]> = {
  name: 'items',
  fetch: async ({ api }, { id }, { from, to }, kind) => {
    const query = { from, to, unit: KINDS[kind].unit };
    const { items } = await take(
      api.GET('/api/v1/sites/{id}/energy', { params: { path: { id }, query } }),
    );
    return items;
  },
  // Those that have not begun are left out, so the last one ends in the future until all are over.
  endOf: (items) => items.at(-1)?.end,
};

/**
 * All hours of a day, a month or a year. Only whole ones are used, so there is something new when the last one is
 * over: for a year, each answer has 180 kB.
 */
export const HOURS: Source<EnergyItem[]> = {
  ...ITEMS,
  name: 'hours',
  nextAt: (items) => Date.parse(items.at(-1)?.end ?? '') + SETTLED_AFTER_MS || 0,
};

/** Days beside something that shows the present. That of today is known better from there. */
const DAYS_EVERY_MS = 10 * MINUTE_MS;
const DAYS: Source<EnergyItem[]> = {
  ...ITEMS,
  name: 'days',
  nextAt: (_, time) => time + DAYS_EVERY_MS,
};

/** They do not say themselves when the time ends for which they were asked. */
type Events = Periods & { readonly end: number };

export const EVENTS: Source<Events> = {
  name: 'periods',
  fetch: async ({ api }, { id, timezone }, { from, to }) => {
    const periods = await take(
      api.GET('/api/v1/sites/{id}/periods', { params: { path: { id }, query: { from, to } } }),
    );
    return { ...periods, end: startOf(to, timezone) };
  },
  endOf: ({ end }) => end,
};

/** How long an answer came after the end of what it is about. Negative if that was not over. */
function ageAtArrival<T>(source: Source<T>, { value, time }: Fetched<T>): number {
  const end = source.endOf(value);
  return end === undefined ? -1 : time - (typeof end === 'number' ? end : Date.parse(end));
}

/** Fetches something about some days, and keeps it. `kind` says into what they are divided. */
export function usePart<T>(
  source: Source<T>,
  site: Site,
  days: Days,
  canFetch: boolean,
  kind: Kind = 'day',
) {
  const session = useSession();
  const { from, to } = days;
  const query = useQuery({
    queryKey: ['history', site.id, source.name, from, to, KINDS[kind].unit],
    queryFn: async (): Promise<Fetched<T>> => {
      const value = await source.fetch(session, site, days, kind);
      return { value, at: now(), time: session.clock.now() };
    },
    enabled: canFetch,
    staleTime: ({ state }) => {
      const fetched = state.data as Fetched<T> | undefined;
      const age = fetched ? ageAtArrival(source, fetched) : -1;
      if (age < SETTLED_AFTER_MS) {
        return fetched && source.nextAt
          ? Math.max(source.nextAt(fetched.value, fetched.time) - fetched.time, 0)
          : 0;
      }
      return age < FINAL_AFTER_MS ? RECENT_FOR_MS : Number.POSITIVE_INFINITY;
    },
    gcTime: KEEP_MS,
    // It pauses while the page is hidden, and ends when another period is chosen.
    retry: (_, error) => isTemporary(error) && !session.signal.aborted,
    retryDelay: patientDelay,
  });
  const { data, error, errorUpdatedAt, dataUpdatedAt, failureCount, failureReason, refetch } =
    query;

  const isOpen = data === undefined || ageAtArrival(source, data) < SETTLED_AFTER_MS;
  // A single failure can be over in a second.
  const isRetrying = failureCount > 1 && isTemporary(failureReason);
  const value = data?.value ?? null;
  const time = data?.time ?? null;
  const nextAt = data ? (source.nextAt?.(data.value, data.time) ?? 0) : 0;
  const isDue = useCallback(() => session.clock.now() >= nextAt, [session, nextAt]);
  const isLate = session.clock.now() >= nextAt + OLD_MS;
  const asOf = data && isOpen && isLate && elapsedSince(data.at) >= OLD_MS ? time : null;
  const hasFailed = value === null && (isRetrying || errorUpdatedAt > dataUpdatedAt);
  const part = useMemo(
    (): Part<T> => ({ value, time, asOf, hasFailed }),
    [value, time, asOf, hasFailed],
  );
  return {
    part,
    isOpen,
    isDue,
    refetch,
    failure: isRetrying ? failureReason : null,
    isMissing: isNotFound(error),
  };
}

/**
 * The power of a part of a week, which the server gives by the minute if it is short enough and still has
 * that. Like the week, it goes on as long as it is not over. `days` is `null` if none is wanted.
 */
export function usePartOfWeek(site: Site, week: Period, days: Days | null, canFetch: boolean) {
  const { clock } = useSession();
  const isWanted = canFetch && days !== null;
  const { part, isOpen, refetch } = usePart(POWER, site, days ?? week, isWanted);
  const update = useCallback(() => void refetch({ cancelRefetch: false }), [refetch]);
  useUpdates(isWanted && isOpen, clock, update);
  return days ? part : null;
}

/** Every hour of a period, for what is only there if somebody wants to see it. */
export function useHours(site: Site, period: Period, canFetch: boolean): Part<EnergyItem[]> {
  const { clock } = useSession();
  const hours = usePart(HOURS, site, period, canFetch, 'day');
  useRenewal(canFetch, clock, [hours]);
  return hours.part;
}

/** Some days for 「現在」, up to today or not. */
export function useDays(site: Site, days: Days, canFetch: boolean): Part<EnergyItem[]> {
  const { clock } = useSession();
  const fetching = usePart(DAYS, site, days, canFetch, 'month');
  useRenewal(canFetch, clock, [fetching]);
  return fetching.part;
}

/** The first and the last day with data. `null` until it is known. */
export function useExtent(site: Site, canFetch: boolean): Extent | null {
  const session = useSession();
  const { data } = useQuery({
    queryKey: ['history', site.id, 'extent'],
    queryFn: () =>
      take(session.api.GET('/api/v1/sites/{id}/extent', { params: { path: { id: site.id } } })),
    enabled: canFetch,
    // Only a home without any data gets a first day.
    staleTime: ({ state }) => (state.data?.first_day ? 60 * MINUTE_MS : 0),
    refetchInterval: ({ state }) => (state.data?.first_day ? false : MINUTE_MS),
    gcTime: KEEP_MS,
    retry: (_, error) => isTemporary(error) && !session.signal.aborted,
    retryDelay: patientDelay,
  });
  return data ?? null;
}
