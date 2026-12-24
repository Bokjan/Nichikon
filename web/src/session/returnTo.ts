import type { Location } from 'react-router';

/** What is kept in the history entry of the login page. */
interface LoginState {
  returnTo: string;
}

/**
 * Remembers where the user wanted to go, for after the login. Without what follows a `#`: no screen uses
 * it, but it is where links have their secret, which must not be kept if such a link is misspelt.
 */
export function loginState({ pathname, search }: Location): LoginState {
  return { returnTo: pathname + search };
}

/**
 * Makes one slash of several at the beginning of the address, before the router reads it. They come from
 * putting the address of the server, with a slash at its end, in front of a path.
 */
export function tidyAddress(): void {
  const { pathname, search, hash } = window.location;
  const tidy = pathname.replace(/^\/{2,}/, '/');
  if (tidy !== pathname)
    window.history.replaceState(window.history.state, '', tidy + search + hash);
}

/**
 * Where to go after the login: to the address that was asked for if it belongs to this program, and
 * otherwise to `/`.
 *
 * An address like `https://battery.example//evil.example/` is one of this program, but its path
 * alone is a link to another host. Without a check, a login could end on somebody else's page.
 */
export function returnPath(state: unknown): string {
  if (typeof state !== 'object' || state === null || !('returnTo' in state)) return '/';
  const { returnTo } = state;
  if (typeof returnTo !== 'string' || !returnTo.startsWith('/')) return '/';
  const { origin } = window.location;
  let target: URL;
  try {
    target = new URL(returnTo, origin);
  } catch {
    return '/';
  }
  const isOwn = target.origin === origin && !target.pathname.startsWith('//');
  return isOwn ? target.pathname + target.search + target.hash : '/';
}
