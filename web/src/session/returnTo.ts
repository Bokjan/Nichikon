import type { Location } from 'react-router';

/** What is kept in the history entry of the login page. */
interface LoginState {
  returnTo: string;
}

/** Remembers where the user wanted to go, for after the login. */
export function loginState({ pathname, search, hash }: Location): LoginState {
  return { returnTo: pathname + search + hash };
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
