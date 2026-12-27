import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { type SiteNotifications, take } from '../api/client';
import { isNotFound, isTemporary } from '../api/errors';
import { useSession } from '../session/context';

/** After the server could not be reached. */
const RETRY_MS = 10_000;

/** How the last change goes. `unclear`: there was no answer, and it is not known yet whether it has been saved. */
type Saving =
  | { readonly kind: 'done' | 'saving' }
  | { readonly kind: 'unclear' | 'failed'; readonly error: unknown };

/**
 * Of what in a home the user wants to be notified. Each change is saved at once. The server takes all of them together,
 * so only one request is under way at a time, and changes that come meanwhile go with the next one.
 */
export function useWishes(id: number) {
  const { api, signal } = useSession();
  const queries = useQueryClient();
  const params = { path: { id } };
  /** What is to be saved, as long as it is not certain that it has been. */
  const wanted = useRef<SiteNotifications | null>(null);
  const [shown, setShown] = useState<SiteNotifications | null>(null);
  const [saving, setSaving] = useState<Saving>({ kind: 'done' });
  const options = {
    queryKey: ['notifications', 'site', id],
    queryFn: () => take(api.GET('/api/v1/sites/{id}/notifications', { params })),
  };
  const query = useQuery<SiteNotifications>({
    ...options,
    gcTime: 0,
    refetchInterval: ({ state }) =>
      state.status === 'error' && wanted.current === null ? RETRY_MS : false,
  });
  const isGone = useRef(false);
  useEffect(() => {
    isGone.current = false;
    return () => {
      isGone.current = true;
    };
  }, []);

  /** Asks until there is an answer. `null` if nobody is there any more who wants to know. */
  const findOut = async (): Promise<SiteNotifications | null> => {
    while (!signal.aborted && !isGone.current) {
      try {
        return await queries.fetchQuery(options);
      } catch (error) {
        if (!isTemporary(error)) return null;
      }
      await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
    }
    return null;
  };

  const saveOnce = async (body: SiteNotifications): Promise<Saving> => {
    try {
      // An answer that is under way would show the old choice again.
      await queries.cancelQueries({ queryKey: options.queryKey });
      await take(api.PUT('/api/v1/sites/{id}/notifications', { params, body }));
      queries.setQueryData(options.queryKey, body);
      return { kind: 'done' };
    } catch (error) {
      // The sharing has ended. The list of the homes still has it.
      if (isNotFound(error)) void queries.invalidateQueries({ queryKey: ['sites'] });
      if (isTemporary(error)) {
        setSaving({ kind: 'unclear', error });
        const present = await findOut();
        if (present && isSame(present, body)) return { kind: 'done' };
      }
      return { kind: 'failed', error };
    }
  };

  const save = async () => {
    for (let body = wanted.current; body !== null; body = wanted.current) {
      const result = await saveOnce(body);
      // Changed again meanwhile. The next attempt has everything of this one.
      if (wanted.current !== body) continue;
      wanted.current = null;
      setShown(null);
      setSaving(result);
    }
  };

  const change = (part: Partial<SiteNotifications>) => {
    const before = wanted.current ?? query.data;
    if (!before || saving.kind === 'unclear') return;
    const isRunning = wanted.current !== null;
    wanted.current = { ...before, ...part };
    setShown(wanted.current);
    setSaving({ kind: 'saving' });
    if (!isRunning) void save();
  };

  return {
    /** What the server has. */
    saved: query.data,
    /** With what is being changed. */
    shown: shown ?? query.data,
    saving,
    /** Of asking for it. */
    error: query.error,
    refetch: query.refetch,
    change,
  };
}

const isSame = (one: SiteNotifications, other: SiteNotifications) =>
  one.fault === other.fault &&
  one.islanded === other.islanded &&
  one.collector_offline === other.collector_offline &&
  one.device_not_found === other.device_not_found;
