const KEY = 'nichikon.reloaded';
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
 * that were opened before an update. If it has not helped a moment ago, it would not help now.
 *
 * The error takes its course meanwhile, and a message is shown.
 */
export function reloadForMissingParts(reload = reloadPage): () => void {
  const listener = () => void reloadOnce(PAUSE_MS, () => true, reload);
  window.addEventListener('vite:preloadError', listener);
  return () => window.removeEventListener('vite:preloadError', listener);
}

/**
 * Loads the page again because there is a newer one, unless `isWanted` says at the last moment that it is not
 * the time. Returns `false` if that has just been done, and `true` if it is done or may be tried again.
 */
export function reloadForUpdate(isWanted: () => boolean, reload = reloadPage): Promise<boolean> {
  return reloadOnce(UPDATE_PAUSE_MS, isWanted, reload);
}

/**
 * However often there is a reason: if the same page comes again, it must not go on for ever.
 *
 * Nor does it happen while the server cannot be reached, which does not count. Without a service worker,
 * nothing at all would be left of the page.
 */
async function reloadOnce(pause: number, isWanted: () => boolean, reload: Reload) {
  if (hasReloaded(pause)) return false;
  if (!(await isServerThere()) || !isWanted()) return true;
  if (!remember()) return false;
  reload();
  return true;
}

async function isServerThere(): Promise<boolean> {
  const late = new Promise<false>((resolve) => setTimeout(resolve, PATIENCE_MS, false));
  try {
    const answer = fetch('/', { method: 'HEAD', cache: 'no-store' }).then(({ ok }) => ok);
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

function remember(): boolean {
  try {
    sessionStorage.setItem(KEY, String(Date.now()));
    return true;
  } catch {
    return false;
  }
}
