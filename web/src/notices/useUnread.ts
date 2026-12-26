import { type QueryClient, useQuery } from '@tanstack/react-query';
import { useCallback } from 'react';
import { useMatch } from 'react-router';
import { type Site, take } from '../api/client';
import { OLD_MS, useUpdates } from '../energy/update';
import { elapsedSince, type Moment, now } from '../live/clock';
import { useMinute } from '../live/useMinute';
import { useSession } from '../session/context';

interface Unread {
  readonly hasNew: boolean;
  /** When that was so. */
  readonly at: Moment;
}

const keyOf = (id: number | undefined) => ['unread', id];

/**
 * Whether something has happened in the home that the user has not seen, for the signs on the ways to 「お知らせ」. Asked
 * for at once and then once a minute. To be used in one place, and nothing is asked while `isWanted` is false.
 *
 * Nor is it on the page itself, which finds out what is new by its list and tells the server. The answer would often
 * come between the two, and a sign would appear for a moment. One that is there stays until the server knows.
 */
export function useUnread(site: Site | undefined, isWanted: boolean): boolean {
  const { api, clock } = useSession();
  const id = site?.id;
  const isOnPage = useMatch('/sites/:id/notices')?.params.id === String(id);
  const canFetch = id !== undefined && isWanted && !isOnPage;
  const { data, error, failureCount, refetch } = useQuery({
    queryKey: keyOf(id),
    queryFn: async (): Promise<Unread> => {
      const params = { path: { id: id ?? 0 } };
      const { has_new } = await take(api.GET('/api/v1/sites/{id}/events/unread', { params }));
      return { hasNew: has_new, at: now() };
    },
    enabled: canFetch,
  });
  // One that is still under way is as good as a new one.
  const update = useCallback(() => void refetch({ cancelRefetch: false }), [refetch]);
  useUpdates(canFetch, clock, update);
  // To notice when the last answer gets old.
  useMinute(clock, isWanted);
  if (!data?.hasNew) return false;
  // After a while in a hidden tab, the last answer stands until there is another one, so that the sign does not blink.
  const isWorking = canFetch && error === null && failureCount === 0;
  return isOnPage || isWorking || elapsedSince(data.at) < OLD_MS;
}

/** The server knows that the user has seen everything. An answer that is still on its way may be from before that. */
export async function forgetUnread(queries: QueryClient, { id }: Site): Promise<void> {
  await queries.cancelQueries({ queryKey: keyOf(id) });
  queries.setQueryData<Unread>(keyOf(id), { hasNew: false, at: now() });
}
