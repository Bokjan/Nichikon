import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { type Events, type Site, take } from '../api/client';
import { isNotFound, isTemporary } from '../api/errors';
import { patientDelay } from '../energy/today';
import { type Fetched, OLD_MS } from '../energy/update';
import { useRenewal } from '../history/usePeriod';
import { elapsedSince, now } from '../live/clock';
import { useSession } from '../session/context';
import { forgetUnread } from './useUnread';

/**
 * The server looks every 5 seconds whether something has begun or ended, and twice at a device that has just come back.
 * By then it has written down what the stream has said.
 */
const RECORDED_AFTER_MS = 12_000;

export type Event = Events['events'][number];

/** One of the two lists of a home. */
export interface List {
  /** `null` as long as it has not arrived. */
  readonly value: Events | null;
  /** When it was fetched, by the clock of the server, if that is so long ago that one has to know. */
  readonly asOf: number | null;
  /** Why it is not there. It is asked for again and again. */
  readonly failure: unknown;
}

export interface EventLists {
  readonly recent: List;
  /** What ended before that. It has none if the first one says that there is nothing. */
  readonly older: List;
  /** Those that were new when they were first shown on this screen. */
  readonly isNew: (event: Event) => boolean;
  /** The home is not there any more, or not for this user. */
  readonly isMissing: boolean;
}

/**
 * What has happened in a home: fetched at once, once a minute, and a little after each change of `present`, which is
 * what goes on now. The server is told that the user has seen it.
 *
 * `canFetch` is false while nobody is looking. `isShown` says whether an event is on the screen, once its list is there.
 */
export function useEvents(
  site: Site,
  canFetch: boolean,
  present: string,
  isShown: (event: Event) => boolean,
): EventLists {
  const { clock } = useSession();
  const recent = useList(site, 'recent', null, canFetch);
  const before = recent.query.data?.value.older_before ?? null;
  // Fetched before anybody asks for it: what is new in it is only known until the server has been told that the
  // user has seen everything. It is small.
  const older = useList(site, 'older', before, canFetch && before !== null);
  useRenewal(canFetch, clock, [
    { isOpen: true, isDue, refetch: recent.query.refetch },
    {
      isOpen: before !== null && older.list.value === null,
      isDue,
      refetch: older.query.refetch,
    },
  ]);

  const { refetch } = recent.query;
  const last = useRef(present);
  useEffect(() => {
    if (!canFetch || last.current === present) return;
    last.current = present;
    const timer = setTimeout(() => void refetch({ cancelRefetch: false }), RECORDED_AFTER_MS);
    return () => clearTimeout(timer);
  }, [canFetch, present, refetch]);

  // What was kept from an earlier visit has been seen then.
  const [openedAt] = useState(Date.now);
  const isOfNow = recent.query.dataUpdatedAt >= openedAt;
  const isReady = before === null || older.list.value !== null || older.list.failure !== null;
  const seen = isOfNow ? recent.list.value : null;
  // One that goes on can be on no part of the screen for a while. Then nothing counts as seen, because there is only
  // one mark for all. That ends by itself: at the latest a few minutes after nothing says any more that it goes on, it
  // is in the list. As long as only the stream is refused, `useLive` asks for the present state in another way.
  const isAllShown = seen?.events.every((event) => !event.is_new || isShown(event)) ?? false;
  const canTell = canFetch && isReady && isAllShown;
  useSeen(site, canTell ? seen : null, recent.query.dataUpdatedAt);

  const [marked, setMarked] = useState<ReadonlySet<string>>(new Set());
  const seenOlder = older.query.dataUpdatedAt >= openedAt ? older.list.value : null;
  const fresh = [seen, seenOlder]
    .flatMap((list) => list?.events ?? [])
    .filter((event) => event.is_new && !marked.has(keyOf(event)));
  if (fresh.length > 0) setMarked(new Set([...marked, ...fresh.map(keyOf)]));

  return {
    recent: recent.list,
    older: older.list,
    isNew: (event) => marked.has(keyOf(event)),
    isMissing: isNotFound(recent.query.error),
  };
}

/** There is something new at any time. */
const isDue = () => true;

export const keyOf = ({ kind, start }: Event) => `${kind} ${start}`;

function useList(
  site: Site,
  name: 'recent' | 'older',
  /** Of the older one, the day before which everything has ended. */
  before: string | null,
  canFetch: boolean,
) {
  const session = useSession();
  const query = useQuery({
    queryKey: ['events', site.id, name, before],
    queryFn: async (): Promise<Fetched<Events>> => {
      const params = { path: { id: site.id }, query: before === null ? {} : { before } };
      const value = await take(session.api.GET('/api/v1/sites/{id}/events', { params }));
      return { value, at: now(), time: session.clock.now() };
    },
    enabled: canFetch,
    // Nothing is added any more to what is older. The day changes at midnight, and then the list is another one.
    staleTime: name === 'recent' ? 0 : Number.POSITIVE_INFINITY,
    placeholderData: keepPreviousData,
    // It pauses while the page is hidden.
    retry: (_, error) => isTemporary(error) && !session.signal.aborted,
    retryDelay: patientDelay,
  });
  const { data, error, failureCount, failureReason } = query;
  // A single failure can be over in a second.
  const failure = failureCount > 1 ? failureReason : error;
  const list: List = {
    value: data?.value ?? null,
    asOf: data && elapsedSince(data.at) >= OLD_MS ? data.time : null,
    failure: data ? null : failure,
  };
  return { query, list };
}

/**
 * Tells the server what the user has seen: once for each visit, and again if there is something new. If that fails, it
 * is tried again with the next answer, and nobody has to know.
 */
function useSeen(site: Site, shown: Events | null, updatedAt: number): void {
  const { api, queries } = useSession();
  const last = useRef<string | null>(null);
  const isSending = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: each answer is another chance, also the same one
  useEffect(() => {
    const marks = shown?.seen;
    if (!marks || isSending.current) return;
    const text = JSON.stringify(marks);
    const isNeeded = last.current === null || shown.events.some((event) => event.is_new);
    if (!isNeeded || text === last.current) return;
    isSending.current = true;
    const params = { path: { id: site.id } };
    take(api.PUT('/api/v1/sites/{id}/events/seen', { params, body: marks }))
      .then(
        () => {
          last.current = text;
          void forgetUnread(queries, site);
        },
        () => {},
      )
      .finally(() => {
        isSending.current = false;
      });
  }, [api, queries, site, shown, updatedAt]);
}
