import type { Current, LiveState, Reading } from '../api/client';
import { elapsedSince, type Moment, now } from './clock';
import { retryDelay } from './retry';

/** The server sends a ping every 15 seconds. After more than two are missing, nothing will come. */
export const SILENCE_MS = 35_000;
/** A connection that comes back within this time is not worth mentioning. */
export const LOST_MS = 10_000;
/**
 * The state comes first, and the reading that belongs to it a moment later. After this time, it is
 * clear that there is none. It does not matter how often the device is read: the server keeps the
 * newest reading and sends that at once.
 */
export const SETTLE_MS = 2500;
/** A connection that has lasted this long worked, so the next failure is a new one. */
const STABLE_MS = 10_000;
/** If the server at least begins to send, the waiting time does not grow beyond 8 seconds. */
const MOST_FAILURES_IF_REACHED = 3;
const ONLINE_PAUSE_MS = 1000;
const CHECK_MS = 1000;

/** A reading and when it arrived here. */
export interface TimedReading {
  readonly value: Reading;
  readonly receivedAt: Moment;
}

export interface LiveSnapshot {
  /**
   * - `paused`: nobody is looking, so there is no connection on purpose.
   * - `connecting`: also while waiting for the next attempt.
   * - `connected`: the server sends, or did a moment ago. A connection that comes back in time,
   *   such as after the regular end every 5 minutes, changes nothing here.
   * - `not_found`: the user may not see the site, or it does not exist. This is the end.
   */
  readonly status: 'paused' | 'connecting' | 'connected' | 'not_found';
  /** The newest one. Stays when the connection is lost; see {@link ageOf}. */
  readonly reading: TimedReading | null;
  /** The newest one, as well. */
  readonly state: LiveState | null;
  /** The server has not been reached for more than 10 seconds. */
  readonly isLost: boolean;
  /**
   * Nothing more has to be expected that belongs to what the server has said. Before that, a reading
   * that is missing or old means nothing: somebody has just begun to look, or the server, the
   * collector or the device has just come back.
   */
  readonly isSettled: boolean;
}

/** Seconds since a reading was taken, whatever the clocks of the collector and this device say. */
export function ageOf({ value, receivedAt }: TimedReading): number {
  return value.age_s + elapsedSince(receivedAt) / 1000;
}

/** Why a stream has been refused, found out with an ordinary request. */
export type Reason =
  | { readonly kind: 'not_found' }
  /** Nobody is logged in any more. Whoever asked has already seen to that. */
  | { readonly kind: 'unauthenticated' }
  /** The server answers, so only the stream was refused: too many are open, or it was busy. */
  | { readonly kind: 'available'; readonly current: Current }
  | { readonly kind: 'unavailable' };

export interface LiveOptions {
  readonly url: string;
  /**
   * Asks the server for the state of the site. `EventSource` does not tell with which status it has
   * been refused. Must not throw.
   */
  readonly ask: () => Promise<Reason>;
}

/**
 * Keeps up the stream of a site (`/live`) while somebody is looking.
 *
 * A reading comes every second, and nobody needs them while the page is hidden. So the stream is closed
 * then, which saves the battery of a phone, and opened again when the page returns.
 *
 * `EventSource` could connect again by itself, but only after some of the failures, and always
 * after the same time. So each one is used for a single connection.
 *
 * Can be started again after it has been stopped.
 */
export class LiveConnection {
  readonly #options: LiveOptions;
  readonly #listeners = new Set<() => void>();
  #snapshot: LiveSnapshot = {
    status: 'paused',
    reading: null,
    state: null,
    isLost: false,
    isSettled: false,
  };

  /** Listens for what the page does. `null` when stopped. */
  #page: AbortController | null = null;
  /** The page has said goodbye. It can come back, from the back-forward cache for example. */
  #isAway = false;

  #source: EventSource | null = null;
  /** Changes with each connection, to recognize answers that come too late. */
  #attempt = 0;
  #openedAt: Moment = now();
  /** The next attempt: how long after which moment, and the timer for it. */
  #retry: { from: Moment; delay: number; timer: ReturnType<typeof setTimeout> } | null = null;
  #checkTimer: ReturnType<typeof setInterval> | undefined;
  /** Until everything has arrived. */
  #settleTimer: ReturnType<typeof setTimeout> | undefined;
  /** Attempts that have failed in a row. */
  #failures = 0;
  /** When the server was last heard on this connection, or when it was opened. */
  #heardAt: Moment = now();
  /** When the first event arrived on this connection. */
  #connectedAt: Moment | null = null;
  /** A reading of this connection has been taken. Each one after it is newer. */
  #hasReading = false;
  /** Since when the server has been out of reach. */
  #missingSince: Moment | null = null;
  /** The browser has said that it is offline, and nothing has arrived since. */
  #wasOffline = false;

  constructor(options: LiveOptions) {
    this.#options = options;
  }

  readonly getSnapshot = (): LiveSnapshot => this.#snapshot;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  start(): void {
    if (this.#page) return;
    this.#page = new AbortController();
    this.#isAway = false;
    const { signal } = this.#page;
    const leave = () => {
      this.#isAway = true;
      this.#followPage();
    };
    const comeBack = () => {
      this.#isAway = false;
      this.#followPage();
    };
    // `freeze` and `resume` exist only in Chromium.
    document.addEventListener('visibilitychange', comeBack, { signal });
    document.addEventListener('freeze', leave, { signal });
    document.addEventListener('resume', comeBack, { signal });
    window.addEventListener('pagehide', leave, { signal });
    window.addEventListener('pageshow', comeBack, { signal });
    window.addEventListener('offline', () => this.#goOffline(), { signal });
    window.addEventListener('online', () => this.#goOnline(), { signal });
    this.#followPage();
  }

  stop(): void {
    if (!this.#page) return;
    this.#page.abort();
    this.#page = null;
    this.#pause();
  }

  /** Connects if somebody is looking, and closes the connection if not. */
  #followPage(): void {
    if (this.#snapshot.status === 'not_found') return;
    const isWatched = !this.#isAway && document.visibilityState === 'visible';
    if (!isWatched) this.#pause();
    else if (this.#snapshot.status === 'paused') this.#resume();
  }

  #resume(): void {
    this.#failures = 0;
    this.#missingSince = now();
    this.#update({ status: 'connecting' });
    this.#checkTimer = setInterval(() => this.#check(), CHECK_MS);
    this.#open();
  }

  #pause(): void {
    this.#close();
    clearInterval(this.#checkTimer);
    this.#checkTimer = undefined;
    this.#unsettle();
    this.#missingSince = null;
    this.#wasOffline = false;
    if (this.#snapshot.status !== 'not_found') {
      this.#update({ status: 'paused', isLost: false, isSettled: false });
    }
  }

  #open(): void {
    this.#close();
    this.#openedAt = now();
    this.#heardAt = this.#openedAt;
    const source = new EventSource(this.#options.url);
    this.#source = source;
    source.addEventListener('state', (event) => {
      if (!this.#hear()) return;
      this.#takeState(JSON.parse(event.data) as LiveState);
    });
    source.addEventListener('reading', (event) => {
      if (!this.#hear()) return;
      const value = JSON.parse(event.data) as Reading;
      // A server that has been restarted only knows the last minute that was stored.
      if (this.#hasReading || !this.#isOlder(value)) {
        this.#hasReading = true;
        this.#take(value);
      }
    });
    source.addEventListener('ping', () => this.#hear());
    source.addEventListener('error', () => {
      // The browser would try again by itself after a network error, but not after a refusal.
      const isRefused = source.readyState === EventSource.CLOSED;
      this.#fail();
      if (isRefused) void this.#findReason();
      else this.#retryLater();
    });
  }

  /** Nothing of the present connection is heard after this. */
  #close(): void {
    this.#cancelRetry();
    this.#source?.close();
    this.#source = null;
    this.#attempt += 1;
    this.#connectedAt = null;
    this.#hasReading = false;
  }

  /**
   * Something has arrived. That the connection is open does not count: it can still be silent.
   *
   * Returns whether it may be used. After the device has slept, there can still be events that had
   * arrived before. They come before the regular check, and would look new.
   */
  #hear(): boolean {
    if (this.#isSilent()) {
      this.#giveUp();
      return false;
    }
    this.#cancelRetry();
    this.#heardAt = now();
    this.#connectedAt ??= this.#heardAt;
    this.#missingSince = null;
    this.#wasOffline = false;
    this.#update({ status: 'connected', isLost: false });
    return true;
  }

  #isSilent(): boolean {
    return elapsedSince(this.#heardAt) >= SILENCE_MS;
  }

  /** The connection is dead, although nobody says so. */
  #giveUp(): void {
    this.#fail();
    this.#retryLater();
  }

  /** Together with a change, so that nobody sees the one without the other. */
  #takeState(state: LiveState, change: Partial<LiveSnapshot> = {}): void {
    const { connection, device } = this.#snapshot.state?.collector ?? {};
    const isSame = state.collector.connection === connection && state.collector.device === device;
    if (!isSame) this.#unsettle();
    const isSettled = isSame && this.#snapshot.isSettled;
    this.#update({ ...change, state, isSettled });
    if (!isSettled) this.#settle();
  }

  #settle(): void {
    this.#settleTimer ??= setTimeout(() => {
      this.#settleTimer = undefined;
      this.#update({ isSettled: true });
    }, SETTLE_MS);
  }

  #unsettle(): void {
    clearTimeout(this.#settleTimer);
    this.#settleTimer = undefined;
  }

  #take(value: Reading): void {
    this.#update({ reading: { value, receivedAt: now() } });
  }

  /** The connection has ended or could not be made. After 5 minutes, that is how it should be. */
  #fail(): void {
    if (this.#connectedAt === null) this.#failures += 1;
    else if (elapsedSince(this.#connectedAt) >= STABLE_MS) this.#failures = 0;
    else this.#failures = Math.min(this.#failures + 1, MOST_FAILURES_IF_REACHED);
    this.#missingSince ??= now();
    this.#close();
  }

  #retryLater(delay = retryDelay(this.#failures)): void {
    this.#cancelRetry();
    this.#retry = { from: now(), delay, timer: setTimeout(() => this.#open(), delay) };
  }

  #cancelRetry(): void {
    clearTimeout(this.#retry?.timer);
    this.#retry = null;
  }

  async #findReason(): Promise<void> {
    const attempt = this.#attempt;
    const reason = await this.#options.ask();
    if (attempt !== this.#attempt) return;
    switch (reason.kind) {
      case 'not_found':
        this.#pause();
        this.#update({ status: 'not_found' });
        return;
      case 'unauthenticated':
        this.#pause();
        return;
      case 'available':
        this.#showCurrent(reason.current);
        break;
      case 'unavailable':
        break;
    }
    this.#retryLater();
  }

  /** Shows at least what an ordinary request says, until the server accepts a stream again. */
  #showCurrent({ collector, estimate, health_percent, grid, reading }: Current): void {
    this.#missingSince = null;
    const state = { collector, estimate, health_percent, grid };
    this.#takeState(state, { status: 'connecting', isLost: false });
    if (reading && !this.#isOlder(reading)) this.#take(reading);
  }

  /** Whether a reading that has just arrived was taken before the one that is known. */
  #isOlder(value: Reading): boolean {
    const known = this.#snapshot.reading;
    return known !== null && value.age_s > ageOf(known);
  }

  /**
   * Once a second. Timers stand still while the device sleeps, so the long ones would come late
   * afterwards.
   */
  #check(): void {
    if (this.#source && this.#isSilent()) this.#giveUp();
    if (this.#retry && elapsedSince(this.#retry.from) >= this.#retry.delay) this.#open();
    if (this.#missingSince && elapsedSince(this.#missingSince) >= LOST_MS) {
      this.#unsettle();
      this.#update({ status: 'connecting', isLost: true, isSettled: false });
    }
  }

  /**
   * Browsers can be wrong in both directions, so nothing is closed or left undone because of this.
   */
  #goOffline(): void {
    this.#wasOffline = true;
  }

  /**
   * The best moment for the next attempt, unless the connection has obviously survived. On a poor
   * network, this can come many times in a row, so there is a second between two attempts.
   */
  #goOnline(): void {
    const isWatching = this.#checkTimer !== undefined;
    if (!isWatching || (this.#connectedAt !== null && !this.#wasOffline)) return;
    this.#failures = 0;
    this.#missingSince ??= now();
    const wait = ONLINE_PAUSE_MS - elapsedSince(this.#openedAt);
    if (wait > 0) this.#retryLater(wait);
    else this.#open();
  }

  #update(change: Partial<LiveSnapshot>): void {
    const next = { ...this.#snapshot, ...change };
    const keys = Object.keys(change) as (keyof LiveSnapshot)[];
    if (keys.every((key) => next[key] === this.#snapshot[key])) return;
    this.#snapshot = next;
    for (const listener of this.#listeners) listener();
  }
}
