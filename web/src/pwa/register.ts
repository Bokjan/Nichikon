/**
 * Lets the service worker (`src/worker/`) store the program, so that it starts without a connection.
 *
 * Browsers only have it over HTTPS and on the same computer. Everything works without it as well.
 */
export function registerWorker(isBuilt = import.meta.env.PROD): void {
  if (!isBuilt || !window.isSecureContext || !('serviceWorker' in navigator)) return;
  const register = () => {
    navigator.serviceWorker
      .register('/sw.js')
      // The browser looks for a new one by itself, but takes its time. If something is wrong with the one that
      // it has, this is the way out.
      .then((registration) => registration.update())
      // Not allowed in some private windows, or no connection.
      .catch(() => {});
  };
  // It loads everything that is not needed yet, which has to come after what is.
  if (document.readyState === 'complete') register();
  else window.addEventListener('load', register, { once: true });
}
