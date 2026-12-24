import { QueryClient } from '@tanstack/react-query';
import { type Account, type Api, createApi, type PasswordSet, type Site } from '../api/client';
import { isTemporary } from '../api/errors';
import { ServerClock } from '../live/clock';

/**
 * Everything that belongs to one login: the user, the access to the API and all data that has been
 * fetched. It ends as a whole, so that nothing of it can be left for the next user.
 */
export class Session {
  static #count = 0;

  /** Different for each login. */
  readonly id = ++Session.#count;
  readonly account: Account;
  readonly api: Api;
  readonly clock = new ServerClock();
  readonly queries: QueryClient;
  /** The homes that the user could see at some time. Lets a screen say that the sharing of one has ended. */
  readonly seenSites = new Map<number, Site>();
  /**
   * What has come of a new password: the user has just changed it, which has begun this session, and has not
   * been told yet. All screens begin anew then, so the form itself cannot say it.
   */
  newPassword: PasswordSet | null;
  readonly #controller = new AbortController();

  /** `onExpired` is called when the server does not know the login any more. */
  constructor(
    account: Account,
    onExpired: (session: Session) => void,
    newPassword: PasswordSet | null = null,
  ) {
    this.account = account;
    this.newPassword = newPassword;
    this.api = createApi({
      signal: this.signal,
      onAnswer: (response) => this.clock.hear(response),
      onUnauthenticated: () => onExpired(this),
    });
    this.queries = new QueryClient({
      defaultOptions: {
        queries: {
          retry: (failures, error) => failures < 2 && isTemporary(error),
          // Whether the browser thinks that it is online says little about a server at home.
          networkMode: 'always',
        },
      },
    });
  }

  /** Aborted at the end. The live connection closes with it. */
  get signal(): AbortSignal {
    return this.#controller.signal;
  }

  /** Ends all requests and forgets all data. */
  end(): void {
    this.#controller.abort();
    this.queries.clear();
  }
}
