import { addNotifications } from './push';

/** What the build writes into the worker. */
export interface Build {
  /** Different for each build. The page has it as well. */
  readonly version: string;
  /**
   * Addresses of the files that the page needs, without the page itself, and what is in them, in the form that
   * the browser compares (`integrity`).
   */
  readonly files: Readonly<Record<string, string>>;
}

const PREFIX = 'nichikon-';
/** There is a single page, whatever the address says. */
const PAGE = '/';
/** The names of the files in here depend on their content. */
const HASHED = '/assets/';
/**
 * 401 and 403 are how a proxy asks who is there, often with the page for its login. The others from 400 on
 * mean that the server is not there: it has a page for every address.
 */
const LOGIN_OF_PROXY = [401, 403];
/** Without a connection there is an error at once. This is for a connection that is there, but too bad. */
const PATIENCE_MS = 3000;

/**
 * Lets the program start without a connection.
 *
 * It stores the files of the program, and only when it is installed. Nothing that is fetched later is ever
 * stored: no answer of the API, no address, nothing about a user. So there is nothing to be removed after a
 * logout. All other requests, and with them the live connection, go past it.
 *
 * The page comes from the server whenever that answers in time, and so fits it. Files with a hash in their
 * name are always the right ones, so any version of the worker does for any version of the page. That is why
 * a new one takes over at once.
 */
export function run(scope: ServiceWorkerGlobalScope, { version, files }: Build): void {
  const { caches } = scope;
  const name = PREFIX + version;

  /**
   * Either everything is stored or nothing. The browser tries again when it next looks for a new worker.
   *
   * What is stored is used until the next version, so it has to be right. A proxy can answer with a page for its
   * login, and say that everything is fine.
   */
  async function store(): Promise<void> {
    // It may be there from before the server went back to this version. Made anew, it is the newest one, so
    // that `tidy` keeps the version that is really the one before.
    await caches.delete(name);
    try {
      const cache = await caches.open(name);
      const page = await scope.fetch(PAGE, { cache: 'no-cache' });
      // The server may have been updated since it sent this worker. That page would need other files.
      const text = await page.clone().text();
      if (!page.ok || !text.includes(version)) throw new Error('the page is of another version');
      const fetchFile = async ([path, integrity]: [string, string]) => {
        // Fails with another content, whatever the status says. Not from the memory of the browser, where
        // something wrong would stay.
        const file = await scope.fetch(path, { integrity, cache: 'no-cache' });
        await cache.put(path, file);
      };
      await Promise.all(Object.entries(files).map(fetchFile));
      await cache.put(PAGE, page);
    } catch (error) {
      await caches.delete(name);
      throw error;
    }
  }

  /** Keeps the files of the version before, for pages that are still open and load a part only now. */
  async function tidy(): Promise<void> {
    const others = (await caches.keys()).filter((key) => key.startsWith(PREFIX) && key !== name);
    await Promise.all(others.slice(0, -1).map((key) => caches.delete(key)));
  }

  async function find(path: string): Promise<Response | undefined> {
    try {
      const cache = await caches.open(name);
      return (await cache.match(path)) ?? (await caches.match(path));
    } catch {
      // The storage is broken, or the browser has just emptied it.
      return undefined;
    }
  }

  async function open(request: Request): Promise<Response> {
    const network = scope.fetch(request);
    const patience = new Promise<null>((resolve) => setTimeout(resolve, PATIENCE_MS, null));
    const answer = await Promise.race([network, patience]).catch(() => null);
    // A redirect counts as 0.
    if (answer && (answer.status < 400 || LOGIN_OF_PROXY.includes(answer.status))) return answer;
    return (await find(PAGE)) ?? network;
  }

  addNotifications(scope);
  scope.addEventListener('install', (event) => {
    event.waitUntil(store().then(() => scope.skipWaiting()));
  });
  scope.addEventListener('activate', (event) => event.waitUntil(tidy()));
  scope.addEventListener('fetch', (event) => {
    const { request } = event;
    const { origin, pathname } = new URL(request.url);
    if (request.method !== 'GET' || origin !== scope.location.origin) return;
    if (request.mode === 'navigate') {
      if (isPage(pathname)) event.respondWith(open(request));
    } else if (pathname.startsWith(HASHED) || Object.hasOwn(files, pathname)) {
      event.respondWith(find(pathname).then((file) => file ?? scope.fetch(request)));
    }
  });
}

/** The same rule as in `crates/server/src/web.rs`. */
function isPage(path: string): boolean {
  if (/^\/(api|collector|assets)(\/|$)/.test(path)) return false;
  return !path.slice(path.lastIndexOf('/')).includes('.');
}
