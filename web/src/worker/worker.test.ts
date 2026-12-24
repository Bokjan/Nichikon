import { readFileSync } from 'node:fs';
import { beforeEach, expect, it, vi } from 'vitest';
import { run } from './worker';

const ORIGIN = 'https://battery.example';
const FILES = ['/assets/app-1.js', '/icon.svg'];

type Fetch = (request: Request | string, init?: RequestInit) => Promise<Response>;

/** What a browser gives to a worker, as far as this one uses it. */
class FakeScope {
  readonly location = new URL(ORIGIN);
  readonly skipWaiting = vi.fn(async () => {});
  readonly registration = { unregister: vi.fn(async () => true) };
  readonly stored: Map<string, Map<string, Response>>;
  readonly fetch: Fetch;
  readonly #listeners = new Map<string, (event: unknown) => void>();

  constructor(stored: FakeScope['stored'], fetch: FakeScope['fetch']) {
    this.stored = stored;
    this.fetch = fetch;
  }

  readonly caches = {
    open: async (name: string) => {
      const files = this.stored.get(name) ?? new Map<string, Response>();
      this.stored.set(name, files);
      return {
        match: async (path: string) => files.get(path)?.clone(),
        put: async (path: string, response: Response) => void files.set(path, response),
      };
    },
    match: async (path: string) => {
      for (const files of this.stored.values()) {
        if (files.has(path)) return files.get(path)?.clone();
      }
      return undefined;
    },
    keys: async () => [...this.stored.keys()],
    delete: async (name: string) => this.stored.delete(name),
  };

  addEventListener(name: string, listener: (event: never) => void) {
    this.#listeners.set(name, listener as (event: unknown) => void);
  }

  /** Resolves once everything that the event has to wait for is done. */
  async fire(name: 'install' | 'activate') {
    let done: Promise<unknown> = Promise.resolve();
    this.#listeners.get(name)?.({ waitUntil: (work: Promise<unknown>) => (done = work) });
    await done;
  }

  /** `null` if the browser goes on as if there were no worker. */
  request(
    address: string,
    init: { mode?: string; method?: string } = {},
  ): Promise<Response> | null {
    const { mode = 'no-cors', method = 'GET' } = init;
    // The mode of a real one cannot be set to `navigate`.
    const request = { url: new URL(address, ORIGIN).href, mode, method } as Request;
    let answer: Promise<Response> | null = null;
    this.#listeners.get('fetch')?.({
      request,
      respondWith: (response: Promise<Response>) => (answer = response),
    });
    return answer;
  }

  visit(address: string): Promise<Response> | null {
    return this.request(address, { mode: 'navigate' });
  }
}

/** The build that the server has. */
let version: string;
/** What the network does instead of answering as the server would. */
let network: ((path: string) => Response | Promise<Response>) | null;
let asked: string[];
/** What was wanted with the last request for something. */
let wanted: Map<string, RequestInit | undefined>;
let stored: FakeScope['stored'];

/** What is in a file stands here for its hash. */
const serve: Fetch = async (request, init) => {
  const path = typeof request === 'string' ? request : new URL(request.url).pathname;
  asked.push(path);
  wanted.set(path, init);
  const response = await (network ?? answer)(path);
  if (init?.integrity && init.integrity !== (await response.clone().text())) {
    throw new TypeError('integrity');
  }
  return response;
};

const answer = (path: string): Response => {
  if (path.includes('missing')) return new Response('', { status: 404 });
  return new Response(/\.[^/]*$/.test(path) ? `file of ${version}` : `page of ${version}`);
};

/** The files still come from a cache on the way. */
const stopped = (path: string) => new Response('v1', { status: path === '/' ? 503 : 200 });
/** It says that everything is fine. */
const login = () => new Response('<h1>Login</h1>');
/** The login has expired just after the page. */
const loginLater = (path: string) => (path === '/' ? answer(path) : login());
/** The user has logged in there just after the page. */
const loginBefore = (path: string) => (path === '/' ? login() : answer(path));
const offline = () => Promise.reject(new TypeError('no network'));

function start(build = version, files = FILES): FakeScope {
  const scope = new FakeScope(stored, serve);
  const contents = Object.fromEntries(files.map((path) => [path, `file of ${build}`]));
  run(scope as unknown as ServiceWorkerGlobalScope, { version: build, files: contents });
  return scope;
}

async function install(build = version, files = FILES): Promise<FakeScope> {
  const scope = start(build, files);
  await scope.fire('install');
  await scope.fire('activate');
  return scope;
}

const text = async (answer: Promise<Response> | null) => (await answer)?.text();

beforeEach(() => {
  version = 'v1';
  network = null;
  asked = [];
  wanted = new Map();
  stored = new Map();
});

it('stores the program when it is installed, and nothing after that', async () => {
  const scope = await install();
  expect(scope.skipWaiting).toHaveBeenCalled();
  const paths = () => [...stored].map(([name, files]) => [name, [...files.keys()].sort()]);
  const expected = [['nichikon-v1', ['/', ...FILES]]];
  expect(paths()).toEqual(expected);
  await scope.visit('/sites/1?day=2026-12-24#secret');
  await scope.visit('/invitation#secret');
  await scope.request('/assets/other-9.js');
  expect(paths()).toEqual(expected);
});

it.each([
  ['the live connection', '/api/v1/sites/1/live', {}],
  ['an answer', '/api/v1/account', { mode: 'cors' }],
  ['an address of the API', '/api/v1/account', { mode: 'navigate' }],
  ['the API itself', '/api', { mode: 'navigate' }],
  ['the collector', '/collector/v1', { mode: 'navigate' }],
  ['a file', '/licenses.txt', { mode: 'navigate' }],
  ['a file that the page does not need', '/licenses.txt', {}],
  ['a script that is opened', '/assets/app-1.js', { mode: 'navigate' }],
  ['something else than reading', '/', { method: 'HEAD' }],
  ['a form', '/login', { method: 'POST', mode: 'navigate' }],
  ['another server', 'https://other.example/assets/app-1.js', {}],
])('leaves %s to the browser', async (_, address, init) => {
  const scope = await install();
  expect(scope.request(address, init)).toBeNull();
});

it.each(['/', '/sites/1', '/invitation', '/password-reset', '/apis', '/a.b/c'])(
  'shows the page of the server for %s, and the stored one without a connection',
  async (path) => {
    const scope = await install();
    version = 'v2';
    expect(await text(scope.visit(path))).toBe('page of v2');
    network = offline;
    expect(await text(scope.visit(path))).toBe('page of v1');
  },
);

it.each([
  [502, 'page of v1'],
  [500, 'page of v1'],
  [404, 'page of v1'],
  [400, 'page of v1'],
  // The page for the login of the proxy itself.
  [401, 'from the network'],
  [403, 'from the network'],
  [203, 'from the network'],
])(
  'takes the stored page if the server behind a proxy is stopped (%i)',
  async (status, expected) => {
    const scope = await install();
    network = () => new Response('from the network', { status });
    expect(await text(scope.visit('/'))).toBe(expected);
  },
);

it('passes a redirect on, such as that to the login of a proxy', async () => {
  const scope = await install();
  const redirect = { status: 0, type: 'opaqueredirect' } as Response;
  network = () => redirect;
  expect(await scope.visit('/')).toBe(redirect);
});

it('does not wait for a bad connection for ever', async () => {
  const scope = await install();
  vi.useFakeTimers();
  let answer = (_: Response) => {};
  network = () => new Promise((resolve) => (answer = resolve));
  const visit = scope.visit('/');
  let shown = '';
  void text(visit).then((text) => (shown = text ?? ''));
  await vi.advanceTimersByTimeAsync(2900);
  expect(shown).toBe('');
  await vi.advanceTimersByTimeAsync(200);
  expect(shown).toBe('page of v1');
  // Nothing is stored, so there is nothing else to show.
  stored.clear();
  const second = scope.visit('/');
  await vi.advanceTimersByTimeAsync(10_000);
  answer(new Response('late'));
  expect(await text(second)).toBe('late');
});

it('says that there is no connection if nothing is stored', async () => {
  const scope = await install();
  stored.clear();
  network = offline;
  await expect(scope.visit('/')).rejects.toThrow('no network');
  network = () => new Response('stopped', { status: 502 });
  expect((await scope.visit('/'))?.status).toBe(502);
});

it('takes files from the storage, and others from the server', async () => {
  const scope = await install();
  asked = [];
  expect(await text(scope.request('/assets/app-1.js'))).toBe('file of v1');
  expect(await text(scope.request('/icon.svg'))).toBe('file of v1');
  expect(asked).toEqual([]);
  expect(await text(scope.request('/assets/new-2.js'))).toBe('file of v1');
  expect(asked).toEqual(['/assets/new-2.js']);
});

it('goes on without its storage', async () => {
  const scope = await install();
  scope.caches.open = () => Promise.reject(new Error('broken'));
  expect(await text(scope.request('/icon.svg'))).toBe('file of v1');
  expect(await text(scope.visit('/'))).toBe('page of v1');
});

it('keeps the files of the version before for pages that are still open', async () => {
  for (const build of ['v1', 'v2', 'v3']) {
    version = build;
    await install(build, [`/assets/part-${build}.js`, '/icon.svg']);
  }
  stored.set('of something else', new Map());
  expect([...stored.keys()]).toEqual(['nichikon-v2', 'nichikon-v3', 'of something else']);
  const scope = await install('v3', ['/assets/part-v3.js', '/icon.svg']);
  expect([...stored.keys()]).toContain('of something else');
  network = offline;
  expect(await text(scope.request('/assets/part-v2.js'))).toBe('file of v2');
  // Its name is the same in all of them, so its own comes first.
  expect(await text(scope.request('/icon.svg'))).toBe('file of v3');
  expect(await text(scope.visit('/'))).toBe('page of v3');
});

it.each([
  ['the server has been updated meanwhile', () => (version = 'v2'), FILES],
  ['a file is missing', () => {}, ['/assets/missing.js']],
  ['there is no connection', () => (network = offline), FILES],
  ['the server is stopped', () => (network = stopped), FILES],
  ['a proxy answers with its login', () => (network = login), FILES],
  ['a proxy answers with its login for the page', () => (network = loginBefore), FILES],
  ['a proxy answers with its login for the files', () => (network = loginLater), FILES],
])('is not installed if %s', async (_, happen, files) => {
  version = 'v0';
  await install();
  version = 'v1';
  const scope = start('v1', files);
  happen();
  await expect(scope.fire('install')).rejects.toThrow();
  expect(scope.skipWaiting).not.toHaveBeenCalled();
  // The one before goes on, and nothing half done is left.
  expect([...stored.keys()]).toEqual(['nichikon-v0']);
});

it('asks for each file whether it is still that one', async () => {
  await install();
  expect(wanted.get('/')).toEqual({ cache: 'no-cache' });
  for (const path of FILES) {
    expect(wanted.get(path)).toEqual({ cache: 'no-cache', integrity: 'file of v1' });
  }
});

it('keeps the version before also after the server went back to an old one', async () => {
  for (const build of ['v1', 'v2', 'v1', 'v3']) {
    version = build;
    await install(build, [`/assets/part-${build}.js`]);
  }
  expect([...stored.keys()]).toEqual(['nichikon-v1', 'nichikon-v3']);
});

it('can be removed by the server', async () => {
  await install();
  const scope = new FakeScope(stored, serve);
  const code = readFileSync('../crates/server/src/remove-worker.js', 'utf8');
  new Function('self', code)(scope);
  await scope.fire('install');
  expect(scope.skipWaiting).toHaveBeenCalled();
  await scope.fire('activate');
  expect(stored.size).toBe(0);
  expect(scope.registration.unregister).toHaveBeenCalled();
  expect(scope.visit('/')).toBeNull();
});
