import { type Account, createApi, type PasswordSet, take } from '../api/client';
import { ApiError } from '../api/errors';
import { leaveDevice } from '../notifications/device';
import { Session } from './session';

/** Whether a password has been changed. If it is not certain, the user may have to try both. */
export type NewPassword = 'changed' | 'uncertain';

export type SessionState =
  /** Just started: the server has been asked who is logged in. */
  | { readonly kind: 'checking' }
  /** The server cannot say who is logged in. */
  | { readonly kind: 'unreachable'; readonly error: unknown }
  /**
   * Nobody is logged in: from the start (`absent`), because the session has ended without the user
   * having asked for it here (`ended`), or because of a logout (`logged_out`).
   */
  | {
      readonly kind: 'out';
      readonly reason: 'absent' | 'ended' | 'logged_out';
      /** What has become of a new password for which the logout had to wait. */
      readonly newPassword?: NewPassword | undefined;
    }
  | { readonly kind: 'in'; readonly session: Session }
  /** With `isWaiting`, a new password is still being set, and the logout comes after that. */
  | { readonly kind: 'leaving'; readonly isWaiting: boolean }
  /** The session still exists, because the server could not be told to end it. */
  | { readonly kind: 'logout_failed'; readonly error: unknown };

/** Tells the other tabs that somebody has logged in or out, or that there is a new cookie. */
const CHANNEL = 'nichikon.session';

/**
 * Knows who is logged in.
 *
 * Before a login and a logout it ends everything that is under way. The server renews the cookie
 * from time to time, and an answer to an old request that arrives late would replace the new cookie
 * with the old one.
 *
 * With a new password, there is a new cookie as well. If that fails, though, the user goes on with the
 * same session, so everything else is ended only once it has worked.
 *
 * There is only one of these at a time, since each leaves another cookie behind. None is given up once it
 * has been sent, because nobody would know which cookie there is then. A logout waits for the one before,
 * and everything else is refused with the code `busy`.
 */
export class SessionStore {
  #state: SessionState = { kind: 'checking' };
  readonly #listeners = new Set<() => void>();
  /** Of the request that is not part of a session. There is never more than one. */
  #request = new AbortController();
  /** A login, a logout, a new account or a new password that is under way, which nothing may disturb. */
  #changing: Promise<void> | null = null;
  /** The user has asked for a logout, which is under way or still has to wait. */
  #leaving: Promise<void> | null = null;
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
    if (this.#changing || this.#checks) {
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
    } while (this.#isCheckDue && !this.#changing);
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
      this.#endSession();
      this.#enter(await take(api.POST('/api/v1/auth/login', { body: { username, password } })));
    });
  }

  /**
   * Replaces the password, which logs all other devices out. Throws an {@link ApiError} if it fails, and
   * the session goes on, unless there is another one by now.
   */
  async changePassword(current_password: string, new_password: string): Promise<void> {
    const state = this.#state;
    const username = state.kind === 'in' ? state.session.account.username : null;
    await this.#change(async (api) => {
      const body = { current_password, new_password };
      try {
        const set = await take(api.POST('/api/v1/account/password', { body }));
        this.#enter(set.account, set);
      } catch (error) {
        if (!(error instanceof ApiError) || error.code !== 'unauthenticated') throw error;
        // Another tab may have a new cookie by now, for example after using a link.
        const present = await take(api.GET('/api/v1/account')).catch(() => null);
        if (present !== null && present.username === username) {
          throw new ApiError('session_replaced');
        }
        // Leads to the login, or to whoever is logged in now.
        this.#isCheckDue = true;
        throw error;
      }
    });
  }

  /**
   * Sets a password with the token of a link, and logs in as the user for whom it is. Returns also what has
   * been withdrawn. Throws an {@link ApiError} if it fails, and whoever is
   * logged in stays so.
   */
  async resetPassword(token: string, new_password: string): Promise<PasswordSet> {
    let set: PasswordSet | null = null;
    await this.#change(async (api) => {
      const body = { token, new_password };
      set = await take(api.POST('/api/v1/password-resets/complete', { body }));
      this.#enter(set.account);
    });
    if (!set) throw new Error('no answer');
    return set;
  }

  /**
   * Creates an account with the token of an invitation, and logs in with it. Returns the number of the home
   * that can be seen now, or `null` if the invitation was only for an account. Throws an {@link ApiError} if
   * it fails, and whoever is logged in stays so.
   */
  async signUp(token: string, username: string, new_password: string): Promise<number | null> {
    let site: number | null = null;
    await this.#change(async (api) => {
      const body = { token, username, new_password };
      const { account, site_id } = await take(api.POST('/api/v1/invitations/accept', { body }));
      site = site_id;
      this.#enter(account);
    });
    return site;
  }

  /** Does not throw. If it fails, the state says so. */
  logout(): Promise<void> {
    this.#leaving ??= this.#logout().finally(() => {
      this.#leaving = null;
    });
    return this.#leaving;
  }

  async #logout(): Promise<void> {
    this.#endSession();
    // Also if the server cannot be told. The logout does not wait for it.
    void leaveDevice();
    let newPassword: NewPassword | undefined;
    // This can only be a new password: nobody can log out while logging in.
    if (this.#changing) {
      this.#set({ kind: 'leaving', isWaiting: true });
      newPassword = await this.#changing.then(
        () => 'changed' as const,
        () => 'uncertain' as const,
      );
    }
    await this.#change(async (api) => {
      this.#set({ kind: 'leaving', isWaiting: false });
      try {
        await take(api.POST('/api/v1/auth/logout'));
        this.#set({ kind: 'out', reason: 'logged_out', newPassword });
      } catch (error) {
        this.#set({ kind: 'logout_failed', error });
      }
    });
  }

  /** Never resolves without having done it. */
  async #change(change: (api: ReturnType<typeof createApi>) => Promise<void>): Promise<void> {
    if (this.#changing) throw new ApiError('busy');
    const { api } = this.#newRequest();
    this.#changing = change(api);
    try {
      await this.#changing;
      this.#channel?.postMessage(null);
    } finally {
      this.#changing = null;
      // The logout comes at once, and would only stop it.
      if (this.#isCheckDue && !this.#isLogoutWaiting()) void this.check();
    }
  }

  #isLogoutWaiting(): boolean {
    return this.#state.kind === 'leaving' && this.#state.isWaiting;
  }

  /** Ends the last request that was not part of a session. */
  #newRequest() {
    this.#request.abort();
    this.#request = new AbortController();
    const { signal } = this.#request;
    return { api: createApi({ signal }), signal };
  }

  #endSession(): void {
    if (this.#state.kind === 'in') this.#state.session.end();
  }

  #enter(account: Account, newPassword: PasswordSet | null = null): void {
    // It would be shown for a moment before the logout.
    if (this.#isLogoutWaiting()) return;
    this.#endSession();
    const onExpired = (refused: Session) => this.#hearRefusal(refused);
    const session = new Session(account, onExpired, newPassword);
    this.#set({ kind: 'in', session });
  }

  /**
   * An answer has said that nobody is logged in. It may be about a cookie that has been replaced since the
   * request was sent, by this tab or by another one, so the server is asked once more.
   */
  #hearRefusal(session: Session): void {
    // Otherwise the login would appear for a moment while a new password is being set.
    if (!this.#changing) this.#expire(session);
    void this.check();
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
