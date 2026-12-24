import { useQuery } from '@tanstack/react-query';
import { useCallback, useMemo } from 'react';
import type { EnergyItem, Extent, Power, Site, Summary } from '../api/client';
import { take } from '../api/client';
import { isNotFound, isTemporary } from '../api/errors';
import { patientDelay } from '../energy/today';
import { type Fetched, OLD_MS, type Part, useUpdates } from '../energy/update';
import { elapsedSince, now } from '../live/clock';
import { useSession } from '../session/context';
import type { Session } from '../session/session';
import { KINDS, type Period } from './period';

const MINUTE_MS = 60_000;
const DAY_MS = 24 * 60 * MINUTE_MS;
/** So long after its end, the server has the last readings of a period and has added them up. */
const SETTLED_AFTER_MS = 2 * MINUTE_MS;
/**
 * A collector that was without a connection sends what it has kept, up to 7 days later. Before that,
 * a period is asked for again when somebody comes back to it, and after that, never.
 */
const FINAL_AFTER_MS = 8 * DAY_MS;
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
  /** Whether each of them is there or has failed. */
  readonly isSettled: boolean;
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
export function usePeriod(site: Site, period: Period, canFetch: boolean): PeriodState {
  const { clock } = useSession();
  const { hasPower } = KINDS[period.kind];
  const power = usePart(POWER, site, period, canFetch && hasPower);
  const summary = usePart(SUMMARY, site, period, canFetch);
  const items = usePart(ITEMS, site, period, canFetch);
  const parts = hasPower ? [power, summary, items] : [summary, items];

  // The functions stay the same. What is over and has arrived does not change any more.
  const [renewPower, renewSummary, renewItems] = [power, summary, items].map((part) =>
    part.isOpen && parts.includes(part) ? part.refetch : null,
  );
  const update = useCallback(() => {
    for (const renew of [renewPower, renewSummary, renewItems]) {
      // One that is still under way is as good as a new one.
      void renew?.({ cancelRefetch: false });
    }
  }, [renewPower, renewSummary, renewItems]);
  useUpdates(canFetch && parts.some(({ isOpen }) => isOpen), clock, update);

  const isSettled = parts.every(({ part }) => part.value !== null || part.hasFailed);
  const data = useMemo(
    (): PeriodData => ({
      period,
      power: hasPower ? power.part : null,
      summary: summary.part,
      items: items.part,
      isSettled,
    }),
    [period, hasPower, power.part, summary.part, items.part, isSettled],
  );
  return {
    data,
    failure: parts.find(({ failure }) => failure !== null)?.failure ?? null,
    isMissing: parts.some(({ isMissing }) => isMissing),
  };
}

/** How a part is fetched. */
interface Source<T> {
  readonly name: string;
  readonly fetch: (session: Session, id: number, period: Period) => Promise<T>;
  /** Until when there will be something new. */
  readonly endOf: (value: T) => string | undefined;
}

const POWER: Source<Power> = {
  name: 'power',
  fetch: ({ api }, id, { from, to }) =>
    take(api.GET('/api/v1/sites/{id}/power', { params: { path: { id }, query: { from, to } } })),
  endOf: (power) => power.end,
};

const SUMMARY: Source<Summary> = {
  name: 'summary',
  fetch: ({ api }, id, { from, to }) =>
    take(api.GET('/api/v1/sites/{id}/summary', { params: { path: { id }, query: { from, to } } })),
  endOf: (summary) => summary.energy.end,
};

const ITEMS: Source<EnergyItem[]> = {
  name: 'items',
  fetch: async ({ api }, id, { kind, from, to }) => {
    const query = { from, to, unit: KINDS[kind].unit };
    const { items } = await take(
      api.GET('/api/v1/sites/{id}/energy', { params: { path: { id }, query } }),
    );
    return items;
  },
  // Those that have not begun are left out, so the last one ends in the future until all are over.
  endOf: (items) => items.at(-1)?.end,
};

/** How long an answer came after the end of what it is about. Negative if that was not over. */
function ageAtArrival<T>(source: Source<T>, { value, time }: Fetched<T>): number {
  const end = source.endOf(value);
  return end === undefined ? -1 : time - Date.parse(end);
}

function usePart<T>(source: Source<T>, site: Site, period: Period, canFetch: boolean) {
  const session = useSession();
  const { from, to, kind } = period;
  const query = useQuery({
    queryKey: ['history', site.id, source.name, from, to, KINDS[kind].unit],
    queryFn: async (): Promise<Fetched<T>> => {
      const value = await source.fetch(session, site.id, period);
      return { value, at: now(), time: session.clock.now() };
    },
    enabled: canFetch,
    staleTime: ({ state }) => {
      const age = state.data ? ageAtArrival(source, state.data as Fetched<T>) : -1;
      if (age < SETTLED_AFTER_MS) return 0;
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
  const asOf = data && isOpen && elapsedSince(data.at) >= OLD_MS ? time : null;
  const hasFailed = value === null && (isRetrying || errorUpdatedAt > dataUpdatedAt);
  const part = useMemo(
    (): Part<T> => ({ value, time, asOf, hasFailed }),
    [value, time, asOf, hasFailed],
  );
  return {
    part,
    isOpen,
    refetch,
    failure: isRetrying ? failureReason : null,
    isMissing: isNotFound(error),
  };
}

/** Some whole days: from the first one up to the day after the last one. */
export type Days = Pick<Period, 'from' | 'to'>;

/**
 * The power of a part of a week, which the server gives by the minute if it is short enough and still has
 * that. Like the week, it goes on as long as it is not over. `days` is `null` if none is wanted.
 */
export function usePartOfWeek(site: Site, week: Period, days: Days | null, canFetch: boolean) {
  const { clock } = useSession();
  // For one day, this is the same as for its own screen, which then has it already.
  const period = useMemo(
    (): Period => (days ? { ...week, kind: 'day', ...days } : week),
    [week, days],
  );
  const isWanted = canFetch && days !== null;
  const { part, isOpen, refetch } = usePart(POWER, site, period, isWanted);
  const update = useCallback(() => void refetch({ cancelRefetch: false }), [refetch]);
  useUpdates(isWanted && isOpen, clock, update);
  return days ? part : null;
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
