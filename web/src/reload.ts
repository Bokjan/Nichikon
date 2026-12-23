const KEY = 'nichikon.reloaded';
const PAUSE_MS = 60_000;

/**
 * Loads the page again when a part of the program is missing on the server. That happens to pages
 * that were opened before an update. If it has not helped a moment ago, it would not help now, and
 * the error takes its course.
 */
export function reloadForMissingParts(reload = () => window.location.reload()): () => void {
  const listener = (event: Event) => {
    if (!mayReload()) return;
    event.preventDefault();
    reload();
  };
  window.addEventListener('vite:preloadError', listener);
  return () => window.removeEventListener('vite:preloadError', listener);
}

function mayReload(): boolean {
  try {
    const last = Number(sessionStorage.getItem(KEY) ?? 0);
    if (Date.now() - last < PAUSE_MS) return false;
    sessionStorage.setItem(KEY, String(Date.now()));
    return true;
  } catch {
    // Nothing can be remembered, so it could go on for ever.
    return false;
  }
}
