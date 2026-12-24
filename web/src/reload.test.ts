import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { reloadForMissingParts, reloadForUpdate } from './reload';

const reload = vi.fn();
let answer: () => Promise<Response>;
let stop: () => void;

beforeEach(() => {
  vi.useFakeTimers();
  sessionStorage.clear();
  reload.mockReset();
  answer = async () => new Response(null);
  vi.stubGlobal('fetch', () => answer());
  stop = reloadForMissingParts(reload);
});

afterEach(() => stop());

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
  // The next update.
  vi.advanceTimersByTime(60_000);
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

it('reloads for an update once in ten minutes', () => {
  expect(reloadForUpdate(reload)).toBe(true);
  vi.advanceTimersByTime(9 * 60_000);
  expect(reloadForUpdate(reload)).toBe(false);
  expect(reload).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(60_000);
  expect(reloadForUpdate(reload)).toBe(true);
  expect(reload).toHaveBeenCalledTimes(2);
});

it('does not reload if that could not be remembered', async () => {
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('full');
  });
  await fail();
  expect(reloadForUpdate(reload)).toBe(false);
  expect(reload).not.toHaveBeenCalled();
});
