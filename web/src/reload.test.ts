import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { reloadForMissingParts, reloadForUpdate } from './reload';

const reload = vi.fn();
let answer: (path: string, init: RequestInit) => Promise<Response>;
/** Whether it is the time for an update. */
let isWanted: boolean;
const update = async () => {
  const result = reloadForUpdate(() => isWanted, reload);
  await vi.advanceTimersByTimeAsync(0);
  return result;
};
let stop: () => void;
/** As the build writes it into the page. */
const setBuild = (version: string) => {
  document.head.innerHTML = `<meta name="version" content="${version}" />`;
};

beforeEach(() => {
  setBuild('one');
  vi.useFakeTimers();
  sessionStorage.clear();
  reload.mockReset();
  isWanted = true;
  answer = async () => new Response(null);
  vi.stubGlobal('fetch', (path: string, init: RequestInit) => answer(path, init));
  stop = reloadForMissingParts(reload);
});

afterEach(() => {
  stop();
  document.head.innerHTML = '';
});

/** A part of the program could not be loaded. */
async function fail() {
  // The error goes on, and with it to the message on the screen.
  expect(window.dispatchEvent(new Event('vite:preloadError', { cancelable: true }))).toBe(true);
  await vi.advanceTimersByTimeAsync(0);
}

it('reloads once, and not for ever', async () => {
  await fail();
  expect(reload).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(30_000);
  await fail();
  expect(reload).toHaveBeenCalledTimes(1);
  // The same build has come again, and a picture that cannot be loaded is tried again each minute.
  for (let minute = 0; minute < 15; minute++) {
    vi.advanceTimersByTime(60_000);
    await fail();
  }
  expect(reload).toHaveBeenCalledTimes(1);
  // The next update.
  setBuild('two');
  await fail();
  expect(reload).toHaveBeenCalledTimes(2);
});

it.each([
  ['is no connection', () => Promise.reject(new TypeError('no network'))],
  ['is only a proxy', async () => new Response(null, { status: 502 })],
])('keeps the page while there %s', async (_, happen) => {
  answer = happen;
  await fail();
  expect(reload).not.toHaveBeenCalled();
  // That does not count as an attempt.
  answer = async () => new Response(null);
  await fail();
  expect(reload).toHaveBeenCalledTimes(1);
});

it('asks the server itself, and not a memory on the way', async () => {
  const asked = vi.fn(async () => new Response(null));
  answer = asked;
  await fail();
  expect(asked.mock.calls).toEqual([['/', { cache: 'no-store' }]]);
});

it('reloads for an update once in ten minutes', async () => {
  expect(await update()).toBe('done');
  vi.advanceTimersByTime(9 * 60_000);
  expect(await update()).toBe('useless');
  expect(reload).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(60_000);
  expect(await update()).toBe('done');
  expect(reload).toHaveBeenCalledTimes(2);
});

it.each([
  ['there is no connection', () => Promise.reject(new TypeError('no network'))],
  ['there is only a proxy', async () => new Response(null, { status: 404 })],
])('does not reload for an update while %s, and may try again', async (_, happen) => {
  answer = happen;
  expect(await update()).toBe('no page');
  expect(reload).not.toHaveBeenCalled();
  answer = async () => new Response(null);
  expect(await update()).toBe('done');
  expect(reload).toHaveBeenCalledTimes(1);
});

it('does not wait for a server that is too slow', async () => {
  answer = () => new Promise(() => {});
  const result = update();
  await vi.advanceTimersByTimeAsync(3000);
  expect(await result).toBe('no page');
  expect(reload).not.toHaveBeenCalled();
});

it('does not reload for an update if the user has begun something meanwhile', async () => {
  let arrive = (_: Response) => {};
  answer = () => new Promise((resolve) => (arrive = resolve));
  const result = update();
  isWanted = false;
  arrive(new Response(null));
  expect(await result).toBe('not now');
  expect(reload).not.toHaveBeenCalled();
  // That does not count as an attempt.
  isWanted = true;
  answer = async () => new Response(null);
  await update();
  expect(reload).toHaveBeenCalledTimes(1);
});

it('asks for the page as the browser does, because some proxies refuse anything else', async () => {
  answer = async (_, { method = 'GET' }) =>
    new Response(null, { status: method === 'GET' ? 200 : 405 });
  expect(await update()).toBe('done');
});

it('is not kept from it by a time in the future', async () => {
  sessionStorage.setItem('nichikon.reloaded', String(Date.now() + 86_400_000));
  await fail();
  expect(reload).toHaveBeenCalledTimes(1);
  await fail();
  expect(reload).toHaveBeenCalledTimes(1);
});

it.each(['getItem', 'setItem'] as const)(
  'does not reload if that could not be remembered: %s',
  async (name) => {
    vi.spyOn(Storage.prototype, name).mockImplementation(() => {
      throw new Error('forbidden');
    });
    await fail();
    expect(await update()).toBe('useless');
    expect(reload).not.toHaveBeenCalled();
  },
);
