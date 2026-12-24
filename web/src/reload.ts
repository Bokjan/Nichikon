const KEY = 'nichikon.reloaded';
/** For parts that are missing. */
const PAUSE_MS = 60_000;
/** For an update. The old page still works for the most part, so there is no hurry. */
const UPDATE_PAUSE_MS = 10 * 60_000;

type Reload = () => void;
const reloadPage: Reload = () => window.location.reload();

/**
 * Loads the page again when a part of the program is missing on the server. That happens to pages
 * that were opened before an update. If it has not helped a moment ago, it would not help now.
 *
 * The error takes its course meanwhile, and a message is shown. It stays if the server cannot be reached:
 * without a service worker, not even that message would be left after loading the page again.
 */
export function reloadForMissingParts(reload = reloadPage): () => void {
  const listener = async () => {
    if ((await isServerThere()) && mayReload(PAUSE_MS)) reload();
  };
  window.addEventListener('vite:preloadError', listener);
  return () => window.removeEventListener('vite:preloadError', listener);
}

/** Loads the page again because there is a newer one. Returns `false` if that has just been done. */
export function reloadForUpdate(reload = reloadPage): boolean {
  if (!mayReload(UPDATE_PAUSE_MS)) return false;
  reload();
  return true;
}

async function isServerThere(): Promise<boolean> {
  try {
    return (await fetch('/', { method: 'HEAD', cache: 'no-store' })).ok;
  } catch {
    return false;
  }
}

/** However often there is a reason: if the same page comes again, it must not go on for ever. */
function mayReload(pause: number): boolean {
  try {
    const last = Number(sessionStorage.getItem(KEY) ?? 0);
    if (Date.now() - last < pause) return false;
    sessionStorage.setItem(KEY, String(Date.now()));
    return true;
  } catch {
    // Nothing can be remembered, so it could go on for ever.
    return false;
  }
}
