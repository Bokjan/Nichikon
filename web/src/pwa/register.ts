import { limited } from '../limited';

/** Whether the browser has taken the worker, and knows whether there is a newer one. */
let arrival: Promise<unknown> = Promise.resolve();

/** For everything that a worker of a new version, or its removal, needs. It is a few hundred kilobytes. */
const SETTLING_MS = 15_000;

/**
 * Lets the service worker (`src/worker/`) store the program, so that it starts without a connection.
 *
 * Browsers only have it over HTTPS and on the same computer. Everything but notifications works without it as well.
 */
export function registerWorker(isBuilt = import.meta.env.PROD): void {
  if (!isBuilt || !window.isSecureContext || !('serviceWorker' in navigator)) return;
  const load = () =>
    navigator.serviceWorker
      .register('/sw.js')
      // The browser looks for a new one by itself, but takes its time. If something is wrong with the one that
      // it has, this is the way out.
      .then((registration) => registration.update());
  // Not allowed in some private windows, or no connection. Notifications wait for this, so it has a limit.
  const register = () => limited(load(), SETTLING_MS).catch(() => {});
  // It loads everything that is not needed yet, which has to come after what is.
  arrival =
    document.readyState === 'complete'
      ? register()
      : new Promise((resolve) => {
          window.addEventListener('load', () => resolve(register()), { once: true });
        });
}

/**
 * The worker once it runs. `null` if there is none: this is no built version, the browser does not allow it, or the
 * server has just had it removed (`--no-service-worker`), which looks like a new version at first.
 */
export async function findWorker(): Promise<ServiceWorkerRegistration | null> {
  if (!('serviceWorker' in navigator)) return null;
  await arrival;
  const find = () => navigator.serviceWorker.getRegistration().catch(() => undefined);
  const registration = await find();
  const { installing, waiting, active } = registration ?? {};
  const newest = installing ?? waiting ?? active;
  if (newest) await settled(newest);
  const found = await find();
  return found?.active ? found : null;
}

/** Waits until it has taken over or has given up. */
function settled(worker: ServiceWorker): Promise<void> {
  return new Promise((resolve) => {
    const look = () => {
      if (worker.state !== 'activated' && worker.state !== 'redundant') return;
      clearTimeout(timer);
      worker.removeEventListener('statechange', look);
      resolve();
    };
    const timer = setTimeout(resolve, SETTLING_MS);
    worker.addEventListener('statechange', look);
    look();
  });
}
