/** A moment, to measure the time that has passed since then. */
export interface Moment {
  readonly monotonic: number;
  readonly wall: number;
}

export function now(): Moment {
  return { monotonic: performance.now(), wall: Date.now() };
}

/**
 * Milliseconds since a moment, including the time that the device has slept.
 *
 * On most systems `performance.now()` stands still during sleep. The time of day goes on, but
 * jumps when it is corrected. Of both, the longer time is taken: a value that looks too old for a
 * moment does no harm, since the next one comes soon, but an old value must not look new.
 */
export function elapsedSince(moment: Moment): number {
  return Math.max(performance.now() - moment.monotonic, Date.now() - moment.wall);
}
