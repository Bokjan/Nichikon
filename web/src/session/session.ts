import { QueryClient } from '@tanstack/react-query';
import { type Account, type Api, createApi } from '../api/client';
import { ApiError } from '../api/errors';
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
  readonly #controller = new AbortController();

  /** `onExpired` is called when the server does not know the login any more. */
  constructor(account: Account, onExpired: (session: Session) => void) {
    this.account = account;
    this.api = createApi({
      signal: this.signal,
      onAnswer: (response) => this.clock.hear(response),
      onUnauthenticated: () => onExpired(this),
    });
    this.queries = new QueryClient({
      defaultOptions: {
        queries: {
          retry: (failures, error) =>
            failures < 2 && error instanceof ApiError && error.isTemporary,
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
