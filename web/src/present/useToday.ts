import { useQuery } from '@tanstack/react-query';
import { useEffect, useMemo } from 'react';
import type { EnergyItem, Power, Site } from '../api/client';
import { take } from '../api/client';
import { addDays, dateIn } from '../format';
import { elapsedSince, type Moment, now, type ServerClock } from '../live/clock';
import { useSession } from '../session/context';
import type { Session } from '../session/session';
import { limitsOf } from './day';

const MINUTE_MS = 60_000;
/**
 * The collector reads the device at each full minute. A few seconds later, the server has stored the
 * reading, and it adds up the energy every 10 seconds. So this long after the minute, the curves
 * and the totals both have it.
 */
const AFTER_MINUTE_MS = 15_000;
/** Something newer should have come twice by then. As for the readings, see `OLD_S`. */
const OLD_MS = 3 * MINUTE_MS;

/** The next moment at which there is something new, after `now`. */
export function nextUpdate(now: number): number {
  const minutes = Math.floor((now - AFTER_MINUTE_MS) / MINUTE_MS) + 1;
  return minutes * MINUTE_MS + AFTER_MINUTE_MS;
}

/** The curves or the totals of the present day. */
export interface Part<T> {
  /** `null` as long as it has not arrived, also after midnight. */
  readonly value: T | null;
  /** When it was fetched, if that is so long ago that one has to know. */
  readonly asOf: number | null;
  /** There is nothing to show because it could not be fetched. This goes on every minute. */
  readonly hasFailed: boolean;
}

export interface Today {
  readonly power: Part<Power>;
  readonly energy: Part<EnergyItem>;
}

/**
 * The present day at the home: fetched at once, whenever somebody starts to look, and then once a
 * minute. The curves and the totals do not wait for each other, and one can fail without the other.
 *
 * `canFetch` says that somebody is looking and the server can be reached. `minute` is the present
 * one: the day ends with it, whether or not there is a new one.
 */
export function useToday(site: Site, canFetch: boolean, minute: number): Today {
  const { clock } = useSession();
  const [power, fetchPower] = usePart(POWER, site, canFetch, minute);
  const [energy, fetchEnergy] = usePart(ENERGY, site, canFetch, minute);

  useEffect(() => {
    if (!canFetch) return;
    let timer: ReturnType<typeof setTimeout>;
    const update = () => {
      // An answer can put the clock back by up to a second, and then this would be done twice.
      timer = setTimeout(update, nextUpdate(clock.now() + 1000) - clock.now());
      // One that is still under way is as good as a new one.
      void fetchPower({ cancelRefetch: false });
      void fetchEnergy({ cancelRefetch: false });
    };
    update();
    return () => clearTimeout(timer);
  }, [canFetch, clock, fetchPower, fetchEnergy]);

  return { power, energy };
}

/** How a part is fetched for a date. */
interface Source<T> {
  readonly name: string;
  readonly fetch: (session: Session, id: number, date: string) => Promise<T | null>;
}

const POWER: Source<Power> = {
  name: 'power',
  fetch: ({ api }, id, date) =>
    take(api.GET('/api/v1/sites/{id}/power', { params: { path: { id }, query: period(date) } })),
};

const ENERGY: Source<EnergyItem> = {
  name: 'energy',
  fetch: async ({ api }, id, date) => {
    const query = { ...period(date), unit: 'day' } as const;
    const { items } = await take(
      api.GET('/api/v1/sites/{id}/energy', { params: { path: { id }, query } }),
    );
    // Days that have not begun are left out.
    return items[0] ?? null;
  },
};

const period = (date: string) => ({ from: date, to: addDays(date, 1) });

type Limits = Pick<Power, 'start' | 'end'>;

interface Fetched<T> {
  readonly value: T;
  /** When it arrived, to know its age, and what time that was. */
  readonly at: Moment;
  readonly time: number;
}

function usePart<T extends Limits>(
  source: Source<T>,
  site: Site,
  canFetch: boolean,
  minute: number,
) {
  const session = useSession();
  const { data, refetch, errorUpdatedAt, dataUpdatedAt } = useQuery({
    queryKey: ['today', site.id, source.name],
    queryFn: async (): Promise<Fetched<T>> => {
      const value = await fetchToday(session, site, source);
      return { value, at: now(), time: session.clock.now() };
    },
    // Only the effects decide when.
    enabled: false,
  });

  const isOver = data !== undefined && !isWithin(data.value, minute);
  useEffect(() => {
    // Without waiting for the next time that something is fetched anyway.
    if (canFetch && isOver) void refetch({ cancelRefetch: false });
  }, [canFetch, isOver, refetch]);

  const value = data && !isOver ? data.value : null;
  const asOf = data && value && elapsedSince(data.at) >= OLD_MS ? data.time : null;
  // Earlier failures do not count if it has worked since then.
  const hasFailed = value === null && errorUpdatedAt > dataUpdatedAt;
  // The same as long as nothing changes, so that a new reading does not draw the totals and curves.
  const part = useMemo((): Part<T> => ({ value, asOf, hasFailed }), [value, asOf, hasFailed]);
  return [part, refetch] as const;
}

function isWithin(limits: Limits, time: number): boolean {
  const { start, end } = limitsOf(limits);
  return start <= time && time < end;
}

/**
 * Fetches the day that it is at the home.
 *
 * The date is only a guess: this browser may not know the time zone, and before the answer, its
 * clock may have been wrong. The answer has the limits of the day and the time of the server, and if
 * these do not fit, the day before or after it is the right one.
 */
async function fetchToday<T extends Limits>(
  session: Session,
  site: Site,
  source: Source<T>,
): Promise<T> {
  const { clock } = session;
  const guess = () => dateIn(clock.now(), site.timezone);
  let date = guess();
  for (let attempt = 1; attempt <= 3; attempt++) {
    const day = await source.fetch(session, site.id, date);
    if (day && isWithin(day, clock.now())) return day;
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
