import { useQuery } from '@tanstack/react-query';
import { useEffect } from 'react';
import type { EnergyItem, Power, Site } from '../api/client';
import { take } from '../api/client';
import { isTemporary } from '../api/errors';
import { addDays, dateIn, knowsZone } from '../format';
import type { ServerClock } from '../live/clock';
import { useSession } from '../session/context';
import type { Session } from '../session/session';
import { limitsOf } from './power';

type Limits = Pick<Power, 'start' | 'end'>;

export function isWithin(limits: Limits, time: number): boolean {
  const { start, end } = limitsOf(limits);
  return start <= time && time < end;
}

/**
 * Finds the day that it is at the home, by what `fetchDay` answers for a date.
 *
 * The date is only a guess: this browser may not know the time zone, and before the answer, its
 * clock may have been wrong. The answer has the limits of the day and the time of the server, and if
 * these do not fit, the day before or after it is the right one.
 */
export async function findToday<T extends Limits>(
  clock: ServerClock,
  timeZone: string,
  fetchDay: (date: string) => Promise<T | null>,
): Promise<{ date: string; day: T }> {
  const guess = () => dateIn(clock.now(), timeZone);
  let date = guess();
  for (let attempt = 1; attempt <= 3; attempt++) {
    const day = await fetchDay(date);
    if (day && isWithin(day, clock.now())) return { date, day };
    // After an answer, the clock is right, so the guess is better than the first one.
    const better = guess();
    date = better === date ? addDays(date, stepTowards(day, clock)) : better;
  }
  throw new Error('no answer is of today');
}

/** Whether today comes after a day that is not today, or before it. */
function stepTowards(day: Limits | null, clock: ServerClock): 1 | -1 {
  return day && limitsOf(day).end <= clock.now() ? 1 : -1;
}

/** The energy of a day, `null` if it has not begun. */
export async function fetchEnergyOfDay(
  { api }: Session,
  id: number,
  date: string,
): Promise<EnergyItem | null> {
  const query = { from: date, to: addDays(date, 1), unit: 'day' } as const;
  const { items } = await take(
    api.GET('/api/v1/sites/{id}/energy', { params: { path: { id }, query } }),
  );
  return items[0] ?? null;
}

/**
 * The date that it is at the home, by the clock of the server. It changes at midnight there.
 *
 * Only if this browser does not know the time zone, the server has to be asked, and until it has
 * answered, `date` is `null`.
 */
export function useHomeDate(
  site: Site,
  minute: number,
  canFetch: boolean,
): { date: string | null; error: unknown } {
  const session = useSession();
  const isKnown = knowsZone(site.timezone);
  const { data, error, failureCount, failureReason, refetch } = useQuery({
    queryKey: ['date', site.id],
    queryFn: () =>
      findToday(session.clock, site.timezone, (date) => fetchEnergyOfDay(session, site.id, date)),
    enabled: !isKnown && canFetch,
    staleTime: Number.POSITIVE_INFINITY,
    retry: (_, error) => isTemporary(error) && !session.signal.aborted,
    retryDelay: patientDelay,
  });
  const isOver = data !== undefined && !isWithin(data.day, minute);
  useEffect(() => {
    if (canFetch && isOver) void refetch({ cancelRefetch: false });
  }, [canFetch, isOver, refetch]);
  if (isKnown) return { date: dateIn(minute, site.timezone), error: null };
  // Just after midnight, the day that has ended is better than none.
  return { date: data?.date ?? null, error: failureCount > 1 ? failureReason : error };
}

/** Between attempts that go on until one works. */
export function patientDelay(failures: number): number {
  return Math.min(1000 * 2 ** failures, 10_000);
}
