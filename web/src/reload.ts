import { ownVersion } from './pwa/version';

const KEY = 'nichikon.reloaded';
/** Which build it was that has been loaded again. */
const BUILD_KEY = 'nichikon.reloaded.build';
/** For parts that are missing. */
const PAUSE_MS = 60_000;
/** For an update. The old page still works for the most part, so there is no hurry. */
const UPDATE_PAUSE_MS = 10 * 60_000;

/** With a slower server, the service worker would show the old page. */
const PATIENCE_MS = 3000;

type Reload = () => void;
const reloadPage: Reload = () => window.location.reload();

/**
 * Loads the page again when a part of the program is missing on the server. That happens to pages
 * that were opened before an update. If the same build comes again, it has not helped and never will: some
 * parts are tried again each minute, and the page would disappear under its user each time.
 *
 * The error takes its course meanwhile, and a message is shown.
 */
export function reloadForMissingParts(reload = reloadPage): () => void {
  const listener = () => void reloadOnce(PAUSE_MS, isNewBuild, reload);
  window.addEventListener('vite:preloadError', listener);
  return () => window.removeEventListener('vite:preloadError', listener);
}

/**
 * What has become of it. `useless`: it has just been done, or nobody could know afterwards that it has.
 * `no page`: the server does not give one, so nothing has been done. `not now`: `isWanted` has said so.
 */
export type Outcome = 'done' | 'useless' | 'no page' | 'not now';

/**
 * Loads the page again because there is a newer one, unless `isWanted` says at the last moment that it is not
 * the time.
 */
export function reloadForUpdate(isWanted: () => boolean, reload = reloadPage): Promise<Outcome> {
  return reloadOnce(UPDATE_PAUSE_MS, isWanted, reload);
}

/**
 * However often there is a reason: if the same page comes again, it must not go on for ever.
 *
 * Nor does it happen while the server cannot be reached, which does not count. Without a service worker,
 * nothing at all would be left of the page.
 */
async function reloadOnce(
  pause: number,
  isWanted: () => boolean,
  reload: Reload,
): Promise<Outcome> {
  if (hasReloaded(pause)) return 'useless';
  if (!(await isPageThere())) return 'no page';
  if (!isWanted()) return 'not now';
  if (!remember()) return 'useless';
  reload();
  return 'done';
}

/** Asks in the same way as the browser will. There are proxies that refuse `HEAD`. */
async function isPageThere(): Promise<boolean> {
  const late = new Promise<false>((resolve) => setTimeout(resolve, PATIENCE_MS, false));
  try {
    const answer = fetch('/', { cache: 'no-store' }).then(({ ok }) => ok);
    return await Promise.race([answer, late]);
  } catch {
    return false;
  }
}

/** Also if nothing can be remembered, because it could then go on for ever. */
function hasReloaded(pause: number): boolean {
  try {
    const past = Date.now() - Number(sessionStorage.getItem(KEY) ?? 0);
    // It is in the future if the clock has been put back. Nobody knows how long ago that was.
    return 0 <= past && past < pause;
  } catch {
    return true;
  }
}

const build = () => ownVersion() ?? '';

/** Not called if nothing can be remembered. */
const isNewBuild = () => sessionStorage.getItem(BUILD_KEY) !== build();

function remember(): boolean {
  try {
    sessionStorage.setItem(KEY, String(Date.now()));
    sessionStorage.setItem(BUILD_KEY, build());
    return true;
  } catch {
    return false;
  }
}
