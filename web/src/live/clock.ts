/**
 * The time according to the server.
 *
 * It decides which day is today. The clock of the browser may be wrong, and near midnight a few
 * minutes are enough to ask for the wrong day. So it only measures the time since the last answer,
 * each of which has the time in its `Date` header. That is in whole seconds and has been on the way
 * for a moment, so this clock is rather a little slow.
 */
export class ServerClock {
  #last: { readonly time: number; readonly at: Moment } | null = null;

  /** Takes the time from an answer of the server. */
  hear(response: Response): void {
    const time = Date.parse(response.headers.get('Date') ?? '');
    if (!Number.isNaN(time)) this.#last = { time, at: now() };
  }

  /** In milliseconds, as `Date.now()`. Which it is if no answer has said the time. */
  now(): number {
    return this.#last ? this.#last.time + elapsedSince(this.#last.at) : Date.now();
  }
}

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
