import { expect, it, vi } from 'vitest';
import { ServerClock } from './clock';

const answer = (date: string | null) => new Response(null, { headers: date ? { Date: date } : {} });

it('goes by the server and not by the browser', () => {
  vi.useFakeTimers({ now: Date.parse('2031-01-01T00:00:00Z') });
  const clock = new ServerClock();
  expect(clock.now(), 'before any answer').toBe(Date.now());
  clock.hear(answer('Thu, 24 Dec 2026 03:00:00 GMT'));
  vi.advanceTimersByTime(5000);
  expect(new Date(clock.now()).toISOString()).toBe('2026-12-24T03:00:05.000Z');

  // Something in between that takes the header away does not change that.
  clock.hear(answer(null));
  clock.hear(answer('yesterday'));
  expect(new Date(clock.now()).toISOString()).toBe('2026-12-24T03:00:05.000Z');
});
