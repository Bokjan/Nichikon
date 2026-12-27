import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { useVisible } from '../live/useVisible';
import { useSession } from '../session/context';
import { checkDevice, type Device } from './device';
import { MEMORY_KEY } from './memory';

const KEY = ['notifications', 'device'];
/** The server can forget this browser at any time, for example if its push service does not know it any more. */
const INTERVAL_MS = 60_000;
/** After this, what is shown is no longer taken to be true without an answer. */
const PATIENCE_MS = 1000;

/** Whether this browser gets notifications. `isWatched`: it is what the screen is about, so it is asked for again. */
export function useDevice(isWatched: boolean) {
  const session = useSession();
  const queries = useQueryClient();
  const isVisible = useVisible();
  const { data, error, isFetching, refetch } = useQuery<Device>({
    queryKey: KEY,
    queryFn: () => checkDevice(session),
    // Nothing is shown again from before.
    gcTime: 0,
    refetchInterval: ({ state }) => {
      // What has just failed would fail each time, and disturb the push service. Coming back to the page tries it again.
      const hasFailed = state.data?.kind === 'off' && state.data.error !== null;
      return isWatched && isVisible && !hasFailed ? INTERVAL_MS : false;
    },
  });
  useEffect(() => watchBrowser(() => void refetch()), [refetch]);
  const isSlow = useSlow(isFetching);
  return {
    /** `null` before the first answer. */
    device: data ?? (error === null ? null : ({ kind: 'unknown', error } satisfies Device)),
    /** It is being checked, and may be different by now. */
    isUncertain: isSlow,
    refetch,
    /** What has come of a change. */
    show: async (device: Device) => {
      await queries.cancelQueries({ queryKey: KEY });
      queries.setQueryData(KEY, device);
    },
  };
}

/** Notices when the permission changes, or another tab turns it on or off. */
function watchBrowser(look: () => void): () => void {
  let status: PermissionStatus | null = null;
  let isOver = false;
  // Some browsers do not know this name.
  navigator.permissions?.query({ name: 'notifications' }).then(
    (found) => {
      if (isOver) return;
      status = found;
      status.addEventListener('change', look);
    },
    () => {},
  );
  const hear = ({ key }: StorageEvent) => {
    if (key === MEMORY_KEY) look();
  };
  window.addEventListener('storage', hear);
  return () => {
    isOver = true;
    status?.removeEventListener('change', look);
    window.removeEventListener('storage', hear);
  };
}

function useSlow(isRunning: boolean): boolean {
  const [isSlow, setSlow] = useState(false);
  useEffect(() => {
    if (!isRunning) return;
    const timer = setTimeout(setSlow, PATIENCE_MS, true);
    return () => {
      clearTimeout(timer);
      setSlow(false);
    };
  }, [isRunning]);
  return isSlow;
}
