import { describe, expect, it, vi } from 'vitest';
import { FakeServer, failure, json } from '../test/server';
import { createApi, take } from './client';

const ACCOUNT = '/api/v1/account';

function setUp() {
  const server = new FakeServer();
  const controller = new AbortController();
  const onUnauthenticated = vi.fn();
  const api = createApi({ signal: controller.signal, onUnauthenticated });
  return { server, controller, onUnauthenticated, get: () => take(api.GET(ACCOUNT)) };
}

describe('an answer', () => {
  it('is returned', async () => {
    const { server, get, onUnauthenticated } = setUp();
    server.user = 'alice';
    expect(await get()).toMatchObject({ username: 'alice', is_admin: false });
    expect(onUnauthenticated).not.toHaveBeenCalled();
  });

  it('that is an error is thrown with its code', async () => {
    const { server, get, onUnauthenticated } = setUp();
    await expect(get()).rejects.toMatchObject({ code: 'unauthenticated', retryAfter: null });
    expect(onUnauthenticated).toHaveBeenCalledTimes(1);
    const answer = () => failure(429, 'too_many_attempts', { 'Retry-After': '12' });
    server.overrides.set(`GET ${ACCOUNT}`, answer);
    await expect(get()).rejects.toMatchObject({ code: 'too_many_attempts', retryAfter: 12 });
    expect(onUnauthenticated).toHaveBeenCalledTimes(1);
  });

  it('that does not come from the server is recognized', async () => {
    const { server, get } = setUp();
    const html = { headers: { 'Content-Type': 'text/html' } };
    for (const answer of [
      () => new Response('<html>Welcome to the hotel</html>', html),
      () => new Response('Bad Gateway', { ...html, status: 502 }),
      () => json({ message: 'Bad Gateway' }, 502),
    ]) {
      server.overrides.set(`GET ${ACCOUNT}`, answer);
      await expect(get()).rejects.toMatchObject({ code: 'unexpected', isTemporary: true });
    }
  });
});

describe('without an answer', () => {
  it('there is an error of its own', async () => {
    const { server, get } = setUp();
    server.overrides.set(`GET ${ACCOUNT}`, () => Promise.reject(new TypeError('Failed')));
    await expect(get()).rejects.toMatchObject({ code: 'network', isTemporary: true });
  });

  it('it does not wait for ever, not even for the rest of one', async () => {
    vi.useFakeTimers();
    const { server, get } = setUp();
    const never = () => new Promise<Response>(() => {});
    server.overrides.set(`GET ${ACCOUNT}`, never);
    const failed = expect(get()).rejects.toMatchObject({ code: 'network' });
    await vi.advanceTimersByTimeAsync(20_000);
    await failed;
    expect(vi.getTimerCount()).toBe(0);
  });

  it('nothing is reported if the session has ended', async () => {
    const { server, controller, get, onUnauthenticated } = setUp();
    server.overrides.set(`GET ${ACCOUNT}`, () => new Promise<Response>(() => {}));
    const failed = expect(get()).rejects.toMatchObject({ name: 'AbortError' });
    controller.abort();
    await failed;
    await expect(get()).rejects.toMatchObject({ name: 'AbortError' });
    expect(server.requests).toHaveLength(1);
    expect(onUnauthenticated).not.toHaveBeenCalled();
  });
});
