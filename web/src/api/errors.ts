import type { components } from './schema';

export type ErrorCode = components['schemas']['ErrorCode'];

/**
 * What goes wrong before there is an answer of the server:
 *
 * - `network`: nothing answers.
 * - `unexpected`: something else answers, such as the login page of a hotel or a proxy whose server
 *   is stopped.
 *
 * And what this page finds out itself:
 *
 * - `busy`: the user has sent something else before, and there is no answer yet. This was not sent.
 * - `session_replaced`: nothing has been done, because the session has just been replaced by another one
 *   of the same user, in another tab.
 */
export type ClientErrorCode = 'network' | 'unexpected' | 'busy' | 'session_replaced';

/** A request that has failed. */
export class ApiError extends Error {
  /** A server that is newer than this page can have codes that are not listed here. */
  readonly code: ErrorCode | ClientErrorCode | (string & {});
  /** Seconds after which another attempt makes sense, if the server says so. */
  readonly retryAfter: number | null;

  constructor(code: ApiError['code'], retryAfter: number | null = null) {
    super(code);
    this.name = 'ApiError';
    this.code = code;
    this.retryAfter = retryAfter;
  }

  /** The error that an answer describes. */
  static from(response: Response, body: unknown): ApiError {
    const code =
      typeof body === 'object' && body !== null && 'code' in body && typeof body.code === 'string'
        ? body.code
        : 'unexpected';
    const seconds = Number.parseInt(response.headers.get('Retry-After') ?? '', 10);
    return new ApiError(code, Number.isNaN(seconds) ? null : seconds);
  }

  /** Whether the same request can succeed a little later. */
  get isTemporary(): boolean {
    return ['network', 'unexpected', 'unavailable'].includes(this.code);
  }
}

/** Whether it makes sense to try again without any change. */
export function isTemporary(error: unknown): boolean {
  return error instanceof ApiError && error.isTemporary;
}

/** Whether what was asked for does not exist, or not for this user. */
export function isNotFound(error: unknown): boolean {
  return error instanceof ApiError && error.code === 'not_found';
}
