import { type Account, createApi, take } from '../api/client';
import { ApiError } from '../api/errors';
import { Session } from './session';

export type SessionState =
  /** Just started: the server has been asked who is logged in. */
  | { readonly kind: 'checking' }
  /** The server cannot say who is logged in. */
  | { readonly kind: 'unreachable'; readonly error: unknown }
  /**
   * Nobody is logged in: from the start (`absent`), because the session has ended without the user
   * having asked for it here (`ended`), or because of a logout (`logged_out`).
   */
  | { readonly kind: 'out'; readonly reason: 'absent' | 'ended' | 'logged_out' }
  | { readonly kind: 'in'; readonly session: Session }
  | { readonly kind: 'leaving' }
  /** The session still exists, because the server could not be told to end it. */
  | { readonly kind: 'logout_failed'; readonly error: unknown };

/** Tells the other tabs that somebody has logged in or out. */
const CHANNEL = 'nichikon.session';

/**
 * Knows who is logged in.
 *
 * Before a login and a logout it ends everything that is under way. The server renews the cookie
 * from time to time, and an answer to an old request that arrives late would replace the new cookie
 * with the old one.
 */
export class SessionStore {
  #state: SessionState = { kind: 'checking' };
  readonly #listeners = new Set<() => void>();
  /** Of the request that is not part of a session. There is never more than one. */
  #request = new AbortController();
  /** A login or logout is under way, which nothing may disturb. */
  #isChanging = false;
  /** Checks that are under way. */
  #checks: Promise<void> | null = null;
  /** There was a reason for a check while it was not possible. */
  #isCheckDue = false;
  /** The user has asked for the present check. */
  #isAsked = false;
  #channel: BroadcastChannel | null = null;

  readonly getState = (): SessionState => this.#state;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  /** Finds out who is logged in, and from then on notices what other tabs do. */
  start(): () => void {
    // Another tab may have logged in as somebody else. Then no request would fail, but this tab
    // would mix the data of both users.
    const check = () => void this.check();
    const checkIfVisible = () => {
      if (document.visibilityState === 'visible') check();
    };
    this.#channel = new BroadcastChannel(CHANNEL);
    this.#channel.addEventListener('message', check);
    // A frozen page may have missed the message.
    document.addEventListener('visibilitychange', checkIfVisible);
    check();
    return () => {
      this.#channel?.close();
      this.#channel = null;
      document.removeEventListener('visibilitychange', checkIfVisible);
      this.#isCheckDue = false;
      this.#request.abort();
    };
  }

  /**
   * Asks the server who is logged in. `isAsked` says that the user wants to go on with whoever that
   * is.
   *
   * Something may have happened since a running check was sent, so there is another one after it. It
   * is not replaced: the server can take 15 seconds, and checks that come more often than that would
   * never get an answer.
   */
  check(isAsked = false): Promise<void> {
    this.#isAsked ||= isAsked;
    if (this.#isChanging || this.#checks) {
      this.#isCheckDue = true;
      return this.#checks ?? Promise.resolve();
    }
    this.#checks = this.#runChecks();
    return this.#checks;
  }

  async #runChecks(): Promise<void> {
    do {
      this.#isCheckDue = false;
      await this.#checkOnce();
    } while (this.#isCheckDue && !this.#isChanging);
    this.#isAsked = false;
    this.#checks = null;
  }

  async #checkOnce(): Promise<void> {
    const { api, signal } = this.#newRequest();
    let account: Account | null;
    try {
      account = await take(api.GET('/api/v1/account'));
    } catch (error) {
      if (signal.aborted) return;
      if (!(error instanceof ApiError) || error.code !== 'unauthenticated') {
        // Whoever is logged in stays so, and the login form keeps what has been typed.
        const { kind } = this.#state;
        if (kind !== 'in' && kind !== 'out' && !this.#isLogoutOpen()) {
          this.#set({ kind: 'unreachable', error });
        }
        return;
      }
      account = null;
    }
    if (signal.aborted) return;
    const state = this.#state;
    if (account === null) {
      if (state.kind === 'in') this.#expire(state.session);
      else if (state.kind === 'logout_failed') this.#set({ kind: 'out', reason: 'logged_out' });
      else if (state.kind !== 'out') this.#set({ kind: 'out', reason: 'absent' });
    } else if (this.#isLogoutOpen()) {
      return;
    } else if (state.kind !== 'in' || state.session.account.username !== account.username) {
      this.#enter(account);
    }
  }

  /** Whoever wanted to log out must not be logged in again without having asked for it. */
  #isLogoutOpen(): boolean {
    return this.#state.kind === 'logout_failed' && !this.#isAsked;
  }

  /** Throws an {@link ApiError} if it fails. */
  async login(username: string, password: string): Promise<void> {
    await this.#change(async (api) => {
      this.#enter(await take(api.POST('/api/v1/auth/login', { body: { username, password } })));
    });
  }

  /** Does not throw. If it fails, the state says so. */
  async logout(): Promise<void> {
    await this.#change(async (api) => {
      this.#set({ kind: 'leaving' });
      try {
        await take(api.POST('/api/v1/auth/logout'));
        this.#set({ kind: 'out', reason: 'logged_out' });
      } catch (error) {
        this.#set({ kind: 'logout_failed', error });
      }
    });
  }

  async #change(change: (api: ReturnType<typeof createApi>) => Promise<void>): Promise<void> {
    if (this.#isChanging) return;
    this.#isChanging = true;
    try {
      const { api } = this.#newRequest();
      if (this.#state.kind === 'in') this.#state.session.end();
      await change(api);
      this.#channel?.postMessage(null);
    } finally {
      this.#isChanging = false;
      if (this.#isCheckDue) void this.check();
    }
  }

  /** Ends the last request that was not part of a session. */
  #newRequest() {
    this.#request.abort();
    this.#request = new AbortController();
    const { signal } = this.#request;
    return { api: createApi({ signal }), signal };
  }

  #enter(account: Account): void {
    if (this.#state.kind === 'in') this.#state.session.end();
    const session = new Session(account, (expired) => this.#expire(expired));
    this.#set({ kind: 'in', session });
  }

  #expire(session: Session): void {
    // One that has been replaced has nothing to say any more.
    if (this.#state.kind !== 'in' || this.#state.session !== session) return;
    session.end();
    this.#set({ kind: 'out', reason: 'ended' });
  }

  #set(state: SessionState): void {
    this.#state = state;
    for (const listener of this.#listeners) listener();
  }
}
