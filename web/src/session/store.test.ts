import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setVisibility } from '../test/page';
import { accountOf, FakeServer, failure, json, later, passwordSetOf } from '../test/server';
import type { Session } from './session';
import { SessionStore } from './store';

const ACCOUNT = 'GET /api/v1/account';
const LOGIN = 'POST /api/v1/auth/login';
const LOGOUT = 'POST /api/v1/auth/logout';
const PASSWORD = 'POST /api/v1/account/password';

let server: FakeServer;
let store: SessionStore;
let stop: () => void;

beforeEach(() => {
  server = new FakeServer();
  store = new SessionStore();
});

afterEach(() => stop());

const kind = () => store.getState().kind;
const checks = () => server.count(ACCOUNT);
/** Long enough for everything that is not held back. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

/** Starts with this user logged in, or nobody. */
async function start(user: string | null) {
  server.user = user;
  stop = store.start();
  await settle();
}

function session(): Session {
  const state = store.getState();
  if (state.kind !== 'in') throw new Error(state.kind);
  return state.session;
}

const account = (username: string) => json(accountOf(username));
const changed = () => json(passwordSetOf(accountOf('alice')));

describe('a check', () => {
  it('is not replaced by the next one, which waits for it', async () => {
    await start(null);
    const [first, second] = [later(), later()];
    server.overrides.set(ACCOUNT, first.wait);
    const before = checks();
    const done = Promise.all([store.check(), store.check(), store.check()]);
    server.overrides.set(ACCOUNT, second.wait);
    await settle();
    expect(checks()).toBe(before + 1);
    expect(server.aborted).toEqual([]);

    first.answer(account('alice'));
    await settle();
    expect(session().account.username).toBe('alice');
    // One for both, because something may have happened since the first was sent.
    expect(checks()).toBe(before + 2);
    second.answer(account('bob'));
    await done;
    expect(session().account.username).toBe('bob');
    expect(checks()).toBe(before + 2);
  });

  it.each([
    ['somebody', () => account('bob')],
    ['nobody', () => failure(401, 'unauthenticated')],
    ['an error', () => failure(503, 'unavailable')],
  ])('that a login has overtaken does not matter: %s', async (_, answer) => {
    const check = later();
    server.overrides.set(ACCOUNT, check.wait);
    await start(null);
    const login = store.login('alice', 'secret');
    expect(server.aborted).toEqual([ACCOUNT]);
    await login;
    check.answer(answer());
    await settle();
    expect(session().account.username).toBe('alice');
  });

  it.each([
    ['somebody', () => account('bob')],
    ['an error', () => failure(503, 'unavailable')],
  ])('that is stopped in the moment of its answer does not matter: %s', async (_, answer) => {
    server.overrides.set(ACCOUNT, () => {
      const response = answer();
      const read = response.arrayBuffer.bind(response);
      // The answer has been read, and nobody has looked at it yet.
      response.arrayBuffer = async () => {
        const body = await read();
        stop();
        return body;
      };
      return response;
    });
    await start(null);
    expect(kind()).toBe('checking');
  });
});

describe('a login or logout', () => {
  it('is not disturbed by a check, which comes afterwards', async () => {
    await start('alice');
    const logout = later();
    server.overrides.set(LOGOUT, logout.wait);
    const done = store.logout();
    const before = checks();
    const other = new BroadcastChannel('nichikon.session');
    other.postMessage(null);
    setVisibility('visible');
    await settle();
    other.close();
    expect(checks()).toBe(before);
    expect(server.aborted).toEqual([]);
    // Meanwhile, somebody has logged in in the other tab.
    server.user = 'bob';
    logout.answer(new Response(null, { status: 204 }));
    await done;
    await settle();
    expect(checks()).toBe(before + 1);
    expect(session().account.username).toBe('bob');
  });

  it.each([
    [LOGIN, () => store.login('bob', 'hidden')],
    [LOGOUT, () => store.logout()],
  ])('ends what is under way before it is sent: %s', async (name, change) => {
    await start('alice');
    const old = session();
    let isEnded = false;
    server.overrides.set(name, () => {
      isEnded = old.signal.aborted;
      return failure(503, 'unavailable');
    });
    await change().catch(() => {});
    expect(isEnded).toBe(true);
  });

  it('is followed by no check if there was no reason for one', async () => {
    await start(null);
    const before = checks();
    await store.login('alice', 'secret');
    await settle();
    expect(checks()).toBe(before);
    expect(server.count(LOGIN)).toBe(1);
  });
});

describe('a new password', () => {
  const change = () => store.changePassword('secret', 'Another-password');

  it('begins a new session, and what is under way in the old one ends', async () => {
    await start('alice');
    const old = session();
    // Its answer could bring the old cookie back.
    server.overrides.set('GET /api/v1/sites', later().wait);
    const request = old.api.GET('/api/v1/sites').catch(() => {});
    await change();
    await request;
    expect(server.aborted).toEqual(['GET /api/v1/sites']);
    expect(old.signal.aborted).toBe(true);
    expect(session()).not.toBe(old);
    expect(session().account.username).toBe('alice');
    expect(session().newPassword).not.toBeNull();
  });

  it.each([
    [403, 'wrong_password'],
    [429, 'too_many_attempts'],
    [503, 'unavailable'],
  ])('that is refused leaves the session as it is: %i', async (status, code) => {
    await start('alice');
    const old = session();
    server.overrides.set(PASSWORD, () => failure(status, code));
    const before = checks();
    await expect(change()).rejects.toMatchObject({ code });
    await settle();
    expect(session()).toBe(old);
    expect(old.signal.aborted).toBe(false);
    expect(session().newPassword).toBeNull();
    expect(checks()).toBe(before);
  });

  it('in a session that has ended elsewhere leads to the login', async () => {
    await start('alice');
    server.user = null;
    await expect(change()).rejects.toMatchObject({ code: 'unauthenticated' });
    await settle();
    expect(store.getState()).toEqual({ kind: 'out', reason: 'ended' });
  });

  it('is not disturbed by a request that still had the old cookie', async () => {
    await start('alice');
    const old = session();
    const answer = later();
    server.overrides.set(PASSWORD, answer.wait);
    const kinds: string[] = [];
    store.subscribe(() => kinds.push(kind()));
    const done = change();
    // The server has already ended the old session, and the new cookie is not here yet.
    server.overrides.set('GET /api/v1/sites', () => failure(401, 'unauthenticated'));
    await old.api.GET('/api/v1/sites');
    await settle();
    expect(session()).toBe(old);
    answer.answer(changed());
    await done;
    await settle();
    expect(session()).not.toBe(old);
    expect(kinds).toEqual(['in']);
  });

  it('in a session that another tab has replaced says so, and the user stays', async () => {
    await start('alice');
    const old = session();
    // The answer is about the old cookie, and the next request has the new one.
    server.overrides.set(PASSWORD, () => failure(401, 'unauthenticated'));
    await expect(change()).rejects.toMatchObject({ code: 'session_replaced' });
    await settle();
    expect(session()).toBe(old);
    // Somebody else is a different matter.
    server.user = 'bob';
    await expect(change()).rejects.toMatchObject({ code: 'unauthenticated' });
    await settle();
    expect(session().account.username).toBe('bob');
    expect(session().newPassword).toBeNull();
  });

  it('is not told to the next user', async () => {
    await start('alice');
    await change();
    expect(session().newPassword).not.toBeNull();
    server.user = 'bob';
    await store.check();
    expect(session().account.username).toBe('bob');
    expect(session().newPassword).toBeNull();
  });

  it('is told to the other tabs, which stay as they are', async () => {
    await start('alice');
    const other = new SessionStore();
    const stopOther = other.start();
    await settle();
    const before = other.getState();
    const count = checks();
    await change();
    await settle();
    expect(checks()).toBe(count + 1);
    expect(other.getState()).toBe(before);
    stopOther();
  });

  it('with a link replaces whoever is logged in, unless it fails', async () => {
    await start('bob');
    const old = session();
    const reset = () => store.resetPassword('token', 'Another-password');
    await expect(reset()).rejects.toMatchObject({ code: 'invalid_link' });
    expect(session()).toBe(old);
    expect(old.signal.aborted).toBe(false);
    server.links.set('token', 'alice');
    await reset();
    expect(session().account.username).toBe('alice');
    expect(old.signal.aborted).toBe(true);
    expect(session().newPassword).toBeNull();
  });
});

describe('while a new password is on its way', () => {
  const change = (next: string) => store.changePassword('secret', next);
  const kinds: string[] = [];
  let answer: ReturnType<typeof later>;
  let first: Promise<void>;

  beforeEach(async () => {
    await start('alice');
    answer = later();
    server.overrides.set(PASSWORD, answer.wait);
    first = change('First-password');
    kinds.length = 0;
    store.subscribe(() => {
      const state = store.getState();
      kinds.push(state.kind === 'leaving' && state.isWaiting ? 'waiting' : state.kind);
    });
  });

  it('nothing else is sent, and nothing looks as if it had been', async () => {
    for (const other of [
      () => change('Second-password'),
      () => store.login('bob', 'hidden'),
      () => store.resetPassword('token', 'Second-password'),
    ]) {
      await expect(other()).rejects.toMatchObject({ code: 'busy' });
    }
    expect(server.requests.filter((name) => name.startsWith('POST'))).toEqual([PASSWORD]);
    expect(server.aborted).toEqual([]);
    answer.answer(changed());
    await first;
    expect(session().newPassword).not.toBeNull();
    // Now there is room for the next one.
    server.overrides.clear();
    await change('Second-password');
    expect(server.users.alice?.password).toBe('Second-password');
  });

  it.each([
    ['changed', changed],
    ['uncertain', () => failure(503, 'unavailable')],
  ])('a logout waits for it: %s', async (newPassword, response) => {
    const old = session();
    const logout = Promise.all([store.logout(), store.logout()]);
    await settle();
    expect(store.getState()).toEqual({ kind: 'leaving', isWaiting: true });
    expect(old.signal.aborted).toBe(true);
    expect(server.count(LOGOUT)).toBe(0);
    expect(server.aborted).toEqual([]);
    answer.answer(response());
    await Promise.allSettled([first, logout]);
    expect(server.count(LOGOUT)).toBe(1);
    expect(server.user).toBeNull();
    expect(store.getState()).toEqual({ kind: 'out', reason: 'logged_out', newPassword });
    // The user was never logged in again in between.
    expect(kinds).toEqual(['waiting', 'leaving', 'out']);
  });

  it('a check that has become necessary comes after the logout', async () => {
    const logout = store.logout();
    void store.check();
    // Meanwhile, somebody has logged in in another tab.
    server.overrides.set(LOGOUT, () => {
      server.user = 'bob';
      return new Response(null, { status: 204 });
    });
    answer.answer(changed());
    await logout;
    await settle();
    expect(session().account.username).toBe('bob');
  });
});

describe('after a failed logout', () => {
  beforeEach(async () => {
    await start('alice');
    server.overrides.set(LOGOUT, () => failure(503, 'unavailable'));
    await store.logout();
    expect(kind()).toBe('logout_failed');
  });

  it('only the user can go back', async () => {
    await store.check();
    expect(kind()).toBe('logout_failed');
    server.overrides.set(ACCOUNT, () => failure(503, 'unavailable'));
    await store.check();
    expect(kind()).toBe('logout_failed');
    server.overrides.clear();
    await store.check(true);
    expect(session().account.username).toBe('alice');
  });

  it('the user can go back while an automatic check is running', async () => {
    const check = later();
    server.overrides.set(ACCOUNT, check.wait);
    void store.check();
    const done = store.check(true);
    check.answer(account('alice'));
    await done;
    expect(session().account.username).toBe('alice');
  });

  it('it is over if the session has ended in another way', async () => {
    server.user = null;
    await store.check();
    expect(store.getState()).toEqual({ kind: 'out', reason: 'logged_out' });
  });
});

describe('the old session ends', () => {
  it('when another user has logged in', async () => {
    await start('alice');
    const old = session();
    old.queries.setQueryData(['sites'], []);
    server.user = 'bob';
    await store.check();
    expect(session()).not.toBe(old);
    expect(old.signal.aborted).toBe(true);
    expect(old.queries.getQueryData(['sites'])).toBeUndefined();
  });

  it('when a request says that nobody is logged in', async () => {
    await start('alice');
    const old = session();
    old.queries.setQueryData(['sites'], []);
    server.user = null;
    await old.api.GET('/api/v1/sites').catch(() => {});
    expect(store.getState()).toEqual({ kind: 'out', reason: 'ended' });
    expect(old.signal.aborted).toBe(true);
    expect(old.queries.getQueryData(['sites'])).toBeUndefined();
  });

  it('only for a moment if the refused request had a cookie that has been replaced since', async () => {
    await start('alice');
    const old = session();
    server.overrides.set('GET /api/v1/sites', () => failure(401, 'unauthenticated'));
    await old.api.GET('/api/v1/sites').catch(() => {});
    expect(kind()).toBe('out');
    await settle();
    expect(session().account.username).toBe('alice');
    expect(session()).not.toBe(old);
  });

  it('but not when the same user is still there', async () => {
    await start('alice');
    const old = session();
    const listener = vi.fn();
    store.subscribe(listener);
    await store.check();
    expect(session()).toBe(old);
    expect(listener).not.toHaveBeenCalled();
  });
});
