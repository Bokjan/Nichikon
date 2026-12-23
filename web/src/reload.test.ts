import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { reloadForMissingParts } from './reload';

const reload = vi.fn();
let stop: () => void;

beforeEach(() => {
  vi.useFakeTimers();
  sessionStorage.clear();
  reload.mockReset();
  stop = reloadForMissingParts(reload);
});

afterEach(() => stop());

/** Whether the error goes on, and with it to the message on the screen. */
function fail(): boolean {
  return window.dispatchEvent(new Event('vite:preloadError', { cancelable: true }));
}

it('reloads once, and not for ever', () => {
  expect(fail()).toBe(false);
  expect(reload).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(30_000);
  expect(fail()).toBe(true);
  expect(reload).toHaveBeenCalledTimes(1);
  // The next update.
  vi.advanceTimersByTime(60_000);
  expect(fail()).toBe(false);
  expect(reload).toHaveBeenCalledTimes(2);
});

it('does not reload if that could not be remembered', () => {
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('full');
  });
  expect(fail()).toBe(true);
  expect(reload).not.toHaveBeenCalled();
});
