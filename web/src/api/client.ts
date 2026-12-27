import createClient, { type Client } from 'openapi-fetch';
import { hearVersion } from '../pwa/version';
import { ApiError } from './errors';
import type { components, paths } from './schema';

export type Api = Client<paths>;
export type Account = components['schemas']['Account'];
export type Current = components['schemas']['Current'];
export type Device = components['schemas']['Device'];
export type EnergyItem = components['schemas']['EnergyItem'];
export type Events = components['schemas']['Events'];
export type Extent = components['schemas']['Extent'];
export type Invitation = components['schemas']['Invitation'];
export type InvitationDetails = components['schemas']['InvitationDetails'];
export type LiveState = components['schemas']['LiveState'];
export type Member = components['schemas']['Member'];
export type NewInvitation = components['schemas']['NewInvitation'];
export type IssuedInvitation = components['schemas']['IssuedInvitation'];
export type PasswordSet = components['schemas']['PasswordSet'];
export type Periods = components['schemas']['Periods'];
export type Power = components['schemas']['Power'];
export type Reading = components['schemas']['Reading'];
export type SiteSettings = components['schemas']['SiteSettings'];
export type Credential = components['schemas']['Credential'];
export type IssuedCredential = components['schemas']['IssuedCredential'];
export type SiteNotifications = components['schemas']['SiteNotifications'];
export type Site = components['schemas']['Site'];
export type Summary = components['schemas']['Summary'];
export type TestResult = components['schemas']['TestResult'];
export type User = components['schemas']['User'];
export type Weather = components['schemas']['Weather'];

/** The server gives up after 15 seconds and says so. After this, nothing will come any more. */
const TIMEOUT_MS = 20_000;

interface Options {
  /** Ends all requests that are under way, and refuses new ones. */
  signal: AbortSignal;
  /** Called for each answer, whatever it says. */
  onAnswer?: (response: Response) => void;
  /** Called for each answer that says that nobody is logged in. */
  onUnauthenticated?: () => void;
}

/**
 * Access to the API of the server. To be used with {@link take}.
 *
 * Paths, parameters and answers have the types of `crates/server/openapi.json`.
 */
export function createApi({ signal, onAnswer, onUnauthenticated }: Options): Api {
  return createClient<paths>({
    baseUrl: window.location.origin,
    fetch: async (request) => {
      const response = await exchange(request, signal);
      onAnswer?.(response);
      if (response.status === 401) onUnauthenticated?.();
      return response;
    },
  });
}

/** What a request has returned. Throws an {@link ApiError} if it has failed. */
export async function take<T>(
  call: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  const { data, error, response } = await call;
  if (!response.ok) throw ApiError.from(response, error);
  return data as T;
}

/**
 * Sends a request and waits for all of its answer, since a connection can also break in the middle
 * of it.
 */
async function exchange(request: Request, signal: AbortSignal): Promise<Response> {
  signal.throwIfAborted();
  // AbortSignal.any() would do this, but is missing in Safari before 17.4.
  const controller = new AbortController();
  const abort = () => controller.abort(signal.reason);
  signal.addEventListener('abort', abort);
  const timer = setTimeout(() => controller.abort(), TIMEOUT_MS);
  try {
    const response = await fetch(request, { signal: controller.signal });
    hearVersion(response);
    const body = await response.arrayBuffer();
    if (response.status === 204) return response;
    if (!response.headers.get('Content-Type')?.startsWith('application/json')) {
      throw new ApiError('unexpected');
    }
    const { status, headers } = response;
    return new Response(body, { status, headers });
  } catch (error) {
    // Not a failure: whoever has ended the session does not want to know.
    signal.throwIfAborted();
    throw error instanceof ApiError ? error : new ApiError('network');
  } finally {
    clearTimeout(timer);
    signal.removeEventListener('abort', abort);
  }
}
