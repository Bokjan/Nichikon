import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Session } from '../session/session';
import { SessionStore } from '../session/store';
import { FakeBrowser, OTHER_KEY, SERVER_KEY } from '../test/browser';
import { accountOf, FakeServer, failure, later } from '../test/server';
import { checkDevice, keepDevice, turnOff, turnOn } from './device';
import { forget, isRemembered, MEMORY_KEY, remember } from './memory';

const STATE = 'GET /api/v1/account/push-subscription';
const REGISTER = 'PUT /api/v1/account/push-subscription';
const REMOVE = 'DELETE /api/v1/account/push-subscription';
const LOGOUT = 'POST /api/v1/auth/logout';

let server: FakeServer;
let browser: FakeBrowser;
let alice: Session;

const sessionOf = (name: string) => new Session(accountOf(name), () => {});
const granted = Promise.resolve<NotificationPermission>('granted');
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const kindOf = async (session = alice) => (await checkDevice(session)).kind;
const isAgreed = () =>
  browser.subscription !== null && browser.subscription.address === server.pushAddress;

/** On, as it is after the user has turned it on. */
async function setOn() {
  browser.permission = 'granted';
  expect((await turnOn(alice, granted)).kind).toBe('on');
  browser.calls.length = 0;
  server.requests.length = 0;
}

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
  server.serverKey = SERVER_KEY;
  browser = new FakeBrowser();
  alice = sessionOf('alice');
});

afterEach(() => browser.remove());

describe('the memory of who has turned it on', () => {
  it('has no names, and knows several', async () => {
    await remember('alice');
    await remember('bob');
    await remember('alice');
    const stored = localStorage.getItem(MEMORY_KEY) ?? '';
    expect(stored).not.toMatch(/alice|bob/);
    expect(stored.split(' ')).toHaveLength(2);
    await forget('alice');
    expect([await isRemembered('alice'), await isRemembered('bob')]).toEqual([false, true]);
    await forget('bob');
    expect(localStorage.getItem(MEMORY_KEY)).toBeNull();
  });

  it('is of nobody if nothing can be stored, or something else is there', async () => {
    localStorage.setItem(MEMORY_KEY, 'something of another version');
    expect(await isRemembered('alice')).toBe(false);
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('forbidden');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('forbidden');
    });
    await remember('alice');
    expect(await isRemembered('alice')).toBe(false);
  });
});

describe('turning it on', () => {
  it('subscribes with the key of the server, and tells it exactly what the browser has', async () => {
    browser.permission = 'granted';
    expect((await turnOn(alice, granted)).kind).toBe('on');
    expect(browser.subscription?.key).toBe(SERVER_KEY);
    expect(server.registered).toEqual([
      {
        address: browser.subscription?.address,
        origin: 'https://battery.example',
        p256dh: 'cDI1NmRo',
        auth: 'YXV0aA',
      },
    ]);
    expect(await kindOf()).toBe('on');
    expect(server.registered).toHaveLength(1);
  });

  it('does nothing without the permission', async () => {
    const device = await turnOn(alice, Promise.resolve('default'));
    expect(device).toMatchObject({ kind: 'off', error: { reason: 'not_allowed' } });
    browser.permission = 'denied';
    expect((await turnOn(alice, Promise.resolve('denied'))).kind).toBe('denied');
    expect(browser.calls).toEqual([]);
    expect(await isRemembered('alice')).toBe(false);
  });

  it('says so if the browser cannot reach its push service', async () => {
    browser.permission = 'granted';
    browser.onSubscribe = () => Promise.reject(new DOMException('', 'AbortError'));
    const device = await turnOn(alice, granted);
    expect(device).toMatchObject({ kind: 'off', error: { reason: 'no_service' } });
    expect(server.count(REGISTER)).toBe(0);
  });

  it('leaves nothing behind if the server refuses it', async () => {
    browser.permission = 'granted';
    server.overrides.set(REGISTER, () => failure(400, 'unknown_push_service'));
    const device = await turnOn(alice, granted);
    expect(device).toMatchObject({ kind: 'off', error: { code: 'unknown_push_service' } });
    expect(browser.subscription).toBeNull();
    expect(await isRemembered('alice')).toBe(false);
  });

  it('does not claim to know if the answer is lost, and finds out later', async () => {
    browser.permission = 'granted';
    server.overrides.set(REGISTER, async (request) => {
      server.pushAddress = (await request.json()).address;
      throw new TypeError('no network');
    });
    expect((await turnOn(alice, granted)).kind).toBe('unknown');
    expect(await kindOf()).toBe('on');
    expect(server.count(REGISTER)).toBe(1);
    expect(await isRemembered('alice')).toBe(true);
  });

  it('removes what somebody else has left in this browser first', async () => {
    browser.permission = 'granted';
    const old = browser.subscribe(OTHER_KEY);
    expect((await turnOn(alice, granted)).kind).toBe('on');
    expect(browser.calls).toEqual(['unsubscribe', 'subscribe']);
    expect(browser.subscription?.address).not.toBe(old);
  });
});

describe('turning it off', () => {
  beforeEach(setOn);

  it('ends it on both sides, and it does not come back', async () => {
    expect(await turnOff(alice)).toEqual({ kind: 'off', wasOn: false, asks: false, error: null });
    expect([browser.subscription, server.pushAddress]).toEqual([null, null]);
    expect(await kindOf()).toBe('off');
    expect(server.registered).toHaveLength(1);
  });

  it('works if only one side can do it', async () => {
    server.overrides.set(REMOVE, () => failure(503, 'unavailable'));
    expect((await turnOff(alice)).kind).toBe('off');
    expect(browser.subscription).toBeNull();
    server.overrides.clear();
    await setOn();
    browser.onUnsubscribe = () => Promise.reject(new Error('broken'));
    expect((await turnOff(alice)).kind).toBe('off');
    expect(server.pushAddress).toBeNull();
  });

  it('fails if neither can', async () => {
    server.overrides.set(REMOVE, () => failure(500, 'internal'));
    browser.onUnsubscribe = () => Promise.reject(new Error('broken'));
    await expect(turnOff(alice)).rejects.toMatchObject({ code: 'internal' });
    expect(isAgreed()).toBe(true);
  });
});

describe('how it is', () => {
  it('is only on if all three agree', async () => {
    const address = browser.subscribe();
    server.pushAddress = address;
    // The permission is missing.
    expect(await kindOf()).toBe('off');
    browser.permission = 'granted';
    expect(await kindOf()).toBe('on');
    await forget('alice');
    server.pushAddress = null;
    expect(await kindOf()).toBe('off');
    server.pushAddress = `${address}/other`;
    expect(await kindOf()).toBe('off');
    server.pushAddress = address;
    browser.subscription = null;
    expect(await kindOf()).toBe('off');
    browser.subscription = { address, key: OTHER_KEY };
    expect(await kindOf()).toBe('off');
    browser.subscription = { address, key: SERVER_KEY };
    expect(await kindOf()).toBe('on');
    browser.permission = 'denied';
    expect(await kindOf()).toBe('denied');
    // Nobody had it on, so nothing was changed by looking.
    expect(browser.calls).toEqual([]);
    expect(server.registered).toEqual([]);
  });

  it('is not known without the server', async () => {
    await setOn();
    for (const answer of [
      () => failure(503, 'unavailable'),
      () => Promise.reject(new TypeError('no network')),
    ]) {
      server.overrides.set(STATE, answer);
      expect(await kindOf()).toBe('unknown');
    }
    expect(browser.calls).toEqual([]);
  });

  it('says what this browser lacks, unless the server has none anyway', async () => {
    const phone = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X)';
    const agent = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(phone);
    expect(await kindOf()).toBe('home_screen');
    server.serverKey = null;
    expect(await kindOf()).toBe('not_set_up');
    server.serverKey = SERVER_KEY;
    // True whatever the server says.
    server.overrides.set(STATE, () => failure(503, 'unavailable'));
    expect(await kindOf()).toBe('home_screen');
    server.overrides.clear();
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('standalone') }));
    expect(await kindOf()).toBe('off');
    Reflect.deleteProperty(window, 'PushManager');
    expect(await kindOf()).toBe('old_ios');
    agent.mockRestore();
    expect(await kindOf()).toBe('unsupported');
    vi.stubGlobal('isSecureContext', false);
    expect(await kindOf()).toBe('insecure');
  });

  it('needs a service worker', async () => {
    browser.hasWorker = false;
    expect(await kindOf()).toBe('no_worker');
  });
});

describe('what has come apart', () => {
  beforeEach(setOn);

  it.each<[string, () => void]>([
    ['the login is new', () => (server.pushAddress = null)],
    ['the server has another key', () => (server.serverKey = OTHER_KEY)],
    ['the browser has lost it', () => (browser.subscription = null)],
    ['the browser has another one', () => void browser.subscribe()],
  ])('is put right if %s', async (_, happen) => {
    happen();
    expect(await kindOf()).toBe('on');
    expect(isAgreed()).toBe(true);
    expect(browser.subscription?.key).toBe(server.serverKey);
    expect(server.registered).toHaveLength(2);
    expect(browser.calls).not.toContain('ask');
  });

  it('gets a new address, since the old one may be dead', async () => {
    const old = browser.subscription?.address;
    server.pushAddress = null;
    await checkDevice(alice);
    expect(browser.subscription?.address).not.toBe(old);
  });

  it('stays as it is without the permission, and comes back with it', async () => {
    browser.setPermission('default');
    expect(await checkDevice(alice)).toEqual({ kind: 'off', wasOn: true, asks: true, error: null });
    browser.setPermission('denied');
    expect(await kindOf()).toBe('denied');
    expect(browser.calls).toEqual([]);
    browser.setPermission('granted');
    expect(await kindOf()).toBe('on');
  });

  it('is left alone for another user', async () => {
    server.user = 'bob';
    server.pushAddress = null;
    expect(await checkDevice(sessionOf('bob'))).toEqual({
      kind: 'off',
      wasOn: false,
      asks: false,
      error: null,
    });
    expect(browser.calls).toEqual([]);
    expect(server.registered).toHaveLength(1);
  });

  it('is put right once for several tabs', async () => {
    server.pushAddress = null;
    const kinds = await Promise.all([kindOf(), kindOf(sessionOf('alice')), kindOf()]);
    expect(kinds).toEqual(['on', 'on', 'on']);
    expect(server.registered).toHaveLength(2);
    expect(isAgreed()).toBe(true);
  });
});

describe('with the locks of the browser', () => {
  afterEach(() => void Reflect.deleteProperty(navigator, 'locks'));
  const setLocks = (request: (name: string, options: object, run: () => void) => Promise<void>) =>
    Object.defineProperty(navigator, 'locks', { value: { request }, configurable: true });

  it('waits for its turn, but not for ever for a tab that sleeps', async () => {
    let release = () => {};
    setLocks(async (_name, _options, run) => {
      await new Promise<void>((resolve) => (release = resolve));
      await run();
    });
    const check = kindOf();
    await settle();
    expect(server.requests).toEqual([]);
    release();
    expect(await check).toBe('off');
    setLocks(() => Promise.reject(new DOMException('', 'TimeoutError')));
    expect(await kindOf()).toBe('off');
    expect(server.count(STATE)).toBe(2);
  });
});

describe('at the start', () => {
  const wait = async () => {
    await vi.advanceTimersByTimeAsync(3000);
    vi.useRealTimers();
    await settle();
  };

  it('is compared, but not before the screen is there', async () => {
    await setOn();
    server.pushAddress = null;
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    keepDevice(alice);
    await vi.advanceTimersByTimeAsync(2900);
    expect(server.requests).toEqual([]);
    await wait();
    expect(server.requests).toEqual([STATE, REGISTER]);
    expect(isAgreed()).toBe(true);
  });

  it.each<[string, () => Promise<void>]>([
    ['only somebody else has turned it on here', () => remember('bob')],
    [
      'the permission is gone',
      async () => {
        await remember('alice');
        browser.permission = 'default';
      },
    ],
  ])('asks neither the server nor the user if %s', async (_, happen) => {
    browser.permission = 'granted';
    await happen();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    keepDevice(alice);
    await wait();
    expect(server.requests).toEqual([]);
    expect(browser.calls).toEqual([]);
  });

  it('can be called off', async () => {
    await setOn();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    keepDevice(alice)();
    await wait();
    expect(server.requests).toEqual([]);
  });
});

describe('a logout', () => {
  let store: SessionStore;
  let stop: () => void;

  beforeEach(async () => {
    await setOn();
    store = new SessionStore();
    stop = store.start();
    await settle();
  });
  afterEach(() => stop());

  const session = () => {
    const state = store.getState();
    if (state.kind !== 'in') throw new Error(state.kind);
    return state.session;
  };

  it('ends it in the browser too, and it comes back with the next login', async () => {
    browser.shown = ['自立運転に切り替わりました'];
    await store.logout();
    await settle();
    expect(browser.subscription).toBeNull();
    expect(browser.shown).toEqual([]);
    await store.login('bob', 'hidden');
    expect(await kindOf(session())).toBe('off');
    await store.logout();
    await store.login('alice', 'secret');
    expect(await kindOf(session())).toBe('on');
    expect(isAgreed()).toBe(true);
    expect(browser.calls).not.toContain('ask');
  });

  it('neither waits for the browser nor fails with it', async () => {
    let fail = () => {};
    browser.onUnsubscribe = () =>
      new Promise((_, reject) => {
        fail = () => reject(new Error('broken'));
      });
    await store.logout();
    expect(store.getState()).toMatchObject({ kind: 'out', reason: 'logged_out' });
    expect(server.count(LOGOUT)).toBe(1);
    await settle();
    fail();
    await settle();
  });

  it('ends it in the browser if the server cannot be told, and going back brings it back', async () => {
    server.overrides.set(LOGOUT, () => failure(503, 'unavailable'));
    await store.logout();
    await settle();
    expect(store.getState().kind).toBe('logout_failed');
    expect(browser.subscription).toBeNull();
    await store.check(true);
    expect(await kindOf(session())).toBe('on');
    expect(isAgreed()).toBe(true);
  });

  it('is not undone by a registration that was under way', async () => {
    server.pushAddress = null;
    let go = () => {};
    browser.onSubscribe = () =>
      new Promise((resolve) => {
        go = resolve;
      });
    const check = checkDevice(session()).catch(() => 'given up');
    await settle();
    await store.logout();
    go();
    expect(await check).toBe('given up');
    await settle();
    expect(server.count(REGISTER)).toBe(0);
    expect(browser.subscription).toBeNull();
  });

  it('is not undone by one that is on its way to the server', async () => {
    server.pushAddress = null;
    server.overrides.set(REGISTER, later().wait);
    const check = checkDevice(session()).catch(() => 'given up');
    await settle();
    expect(server.count(REGISTER)).toBe(1);
    await store.logout();
    expect(await check).toBe('given up');
    await settle();
    expect(browser.subscription).toBeNull();
  });
});
