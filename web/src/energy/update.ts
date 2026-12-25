import { useEffect } from 'react';
import type { Moment, ServerClock } from '../live/clock';

const MINUTE_MS = 60_000;
/**
 * The collector stores a reading for each full minute. A few seconds later, the server has it, and
 * also the average power of the minute before. It adds up the energy every 5 seconds. So this long
 * after the minute, the curves and the totals both have what is new.
 */
const AFTER_MINUTE_MS = 15_000;

/** So long after the end of an hour, a day or more, the server has its last readings and has added them up. */
export const SETTLED_AFTER_MS = 2 * MINUTE_MS;

/** Something newer should have come twice by then. As for the readings, see `OLD_S`. */
export const OLD_MS = 3 * MINUTE_MS;

/** The next moment at which there is something new, after `now`. */
export function nextUpdate(now: number): number {
  const minutes = Math.floor((now - AFTER_MINUTE_MS) / MINUTE_MS) + 1;
  return minutes * MINUTE_MS + AFTER_MINUTE_MS;
}

/**
 * Calls `update` at once, and then each minute when there is something new. Not while `isActive` is
 * false, which it has to be while nobody is looking.
 */
export function useUpdates(isActive: boolean, clock: ServerClock, update: () => void): void {
  useEffect(() => {
    if (!isActive) return;
    let timer: ReturnType<typeof setTimeout>;
    const run = () => {
      // An answer can put the clock back by up to a second, and then this would be done twice.
      timer = setTimeout(run, nextUpdate(clock.now() + 1000) - clock.now());
      update();
    };
    run();
    return () => clearTimeout(timer);
  }, [isActive, clock, update]);
}

/** Something that is fetched for a screen on its own, so that the others can be there without it. */
export interface Part<T> {
  /** `null` as long as it has not arrived. */
  readonly value: T | null;
  /**
   * When it was fetched, by the clock of the server. What it says about a time that is not over is about
   * the time up to then: later, nobody has asked. `null` as long as it has not arrived.
   */
  readonly time: number | null;
  /** The same, but only if that is so long ago that one has to know. */
  readonly asOf: number | null;
  /** There is nothing to show because it could not be fetched. This goes on by itself. */
  readonly hasFailed: boolean;
}

/** An answer, and what is needed to know how old it is. */
export interface Fetched<T> {
  readonly value: T;
  /** When it arrived, to know its age, and what time that was. */
  readonly at: Moment;
  readonly time: number;
}
