import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react';
import { take } from '../api/client';
import { ApiError } from '../api/errors';
import { useSession } from '../session/context';
import type { Session } from '../session/session';
import {
  ageOf,
  LiveConnection,
  type LiveSnapshot,
  type Reason,
  type TimedReading,
} from './connection';

/**
 * Watches a site as long as the component is mounted and the page is visible.
 *
 * To be used once per screen, because each use opens a connection.
 */
export function useLive(siteId: number): LiveSnapshot {
  const session = useSession();
  const connection = useMemo(
    () =>
      new LiveConnection({
        url: `/api/v1/sites/${siteId}/live`,
        ask: () => askWhy(session, siteId),
      }),
    [session, siteId],
  );
  useEffect(() => {
    if (session.signal.aborted) return;
    // Before a logout, the stream has to end at once and not only when React comes to it.
    const stop = () => connection.stop();
    session.signal.addEventListener('abort', stop);
    connection.start();
    return () => {
      session.signal.removeEventListener('abort', stop);
      connection.stop();
    };
  }, [connection, session]);
  return useSyncExternalStore(connection.subscribe, connection.getSnapshot);
}

/** The API client of the session ends the session itself if the answer is 401. */
async function askWhy(session: Session, id: number): Promise<Reason> {
  try {
    const current = await take(
      session.api.GET('/api/v1/sites/{id}/current', { params: { path: { id } } }),
    );
    return { kind: 'available', current };
  } catch (error) {
    if (session.signal.aborted) return { kind: 'unauthenticated' };
    const isMissing = error instanceof ApiError && error.code === 'not_found';
    return { kind: isMissing ? 'not_found' : 'unavailable' };
  }
}

/**
 * Whether a reading is older than this. Looks once a second, but the component is only drawn again
 * when the answer changes. While nobody is looking, nothing runs.
 */
export function useIsOlder(
  reading: TimedReading | null,
  seconds: number,
  isWatched: boolean,
): boolean {
  const subscribe = useCallback(
    (look: () => void) => {
      if (!isWatched) return () => {};
      const timer = setInterval(look, 1000);
      return () => clearInterval(timer);
    },
    [isWatched],
  );
  return useSyncExternalStore(subscribe, () => reading !== null && ageOf(reading) > seconds);
}
