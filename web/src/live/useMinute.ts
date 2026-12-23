import { useCallback, useSyncExternalStore } from 'react';
import type { ServerClock } from './clock';

const MINUTE_MS = 60_000;

/**
 * The present minute according to the server: its start, in milliseconds.
 *
 * What depends on the date or the time of day goes by this, and so changes even if nothing arrives
 * any more. While nobody is looking, nothing runs.
 */
export function useMinute(clock: ServerClock, isWatched: boolean): number {
  const subscribe = useCallback(
    (look: () => void) => {
      if (!isWatched) return () => {};
      let timer: ReturnType<typeof setTimeout>;
      const wait = () => {
        // A second later, because the time of an answer is in whole seconds, rounded down. With the
        // next one, the clock could go back to the minute before.
        const left = MINUTE_MS - (clock.now() % MINUTE_MS) + 1000;
        timer = setTimeout(() => {
          look();
          wait();
        }, left);
      };
      wait();
      return () => clearTimeout(timer);
    },
    [clock, isWatched],
  );
  return useSyncExternalStore(subscribe, () => Math.floor(clock.now() / MINUTE_MS) * MINUTE_MS);
}
