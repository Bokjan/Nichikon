import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';
import { reading } from '../test/eventSource';
import type * as Code from './code';
import { FlowCard } from './FlowCard';

/** Whether files can be fetched, and how often somebody has tried. */
const { network } = vi.hoisted(() => ({ network: { isDown: false, attempts: 0 } }));
vi.mock('./code', async (load) => {
  const real = await load<typeof Code>();
  const laterCode: typeof real.laterCode = (fetch) =>
    real.laterCode(() => {
      network.attempts++;
      return network.isDown ? Promise.reject(new TypeError('Failed to fetch')) : fetch();
    });
  return { ...real, laterCode };
});

const NOON = Date.parse('2026-12-24T03:00:00Z');
const READING = reading();
const HIGHEST = { day: '2026-12-24', solar: 4380, house: 3020 };
const show = (isStale = false, minute = NOON) => (
  <FlowCard
    {...{ isStale, minute, highest: HIGHEST, weather: null }}
    reading={READING}
    isIslanded={false}
    timeZone="Asia/Tokyo"
  />
);

beforeEach(() => {
  network.isDown = true;
  network.attempts = 0;
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
});

const card = () => screen.getByRole('region', { name: '電力の流れ' });
const isShown = (part: string) => card().querySelector(`[class*=_${part}_]`) !== null;
const pass = () => act(() => new Promise<void>((resolve) => setTimeout(resolve)));
const button = () => screen.getByRole('button', { name: '図を切り替える' });
const ticked = () => within(card()).getByRole('button', { pressed: true, hidden: true });
const NOTE = '読み込めないため、「標準」を表示しています。自動でもう一度試します。';

// The code stays once it is there, so each picture can only be used by one test.
it('shows the first picture if the chosen one cannot be loaded, says so, and tries again', async () => {
  localStorage.setItem('nichikon.picture', 'merged');
  const { rerender } = render(show());
  // Until it is known, the place is kept.
  expect([isShown('coming'), isShown('flow')]).toEqual([true, false]);
  await pass();
  expect([isShown('coming'), isShown('flow'), network.attempts]).toEqual([false, true, 1]);
  expect(ticked().textContent).toMatch(/^合流/);
  expect(ticked().textContent).toContain(NOTE);
  // Not with each reading.
  rerender(show());
  await pass();
  expect(network.attempts).toBe(1);
  // A minute later, and there is still no blank in between.
  rerender(show(false, NOON + 60_000));
  expect(isShown('flow')).toBe(true);
  await pass();
  expect([isShown('flow'), network.attempts]).toEqual([true, 2]);
  // The connection is gone, and comes back.
  rerender(show(true, NOON + 60_000));
  await pass();
  network.isDown = false;
  rerender(show(false, NOON + 60_000));
  await vi.waitFor(() => expect(card().querySelector('[data-side]')).not.toBeNull());
  expect(isShown('flow')).toBe(false);
  expect(ticked().textContent).not.toContain(NOTE);
});

it('tries again when the same one is chosen again', async () => {
  localStorage.setItem('nichikon.picture', 'scene');
  render(show());
  await pass();
  // Its title is not on a sky that is not there.
  expect([isShown('flow'), card().dataset.behind]).toEqual([true, undefined]);
  fireEvent.click(button());
  await pass();
  expect(isShown('flow')).toBe(true);
  network.isDown = false;
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: /^風景/ }));
  await vi.waitFor(() => expect(isShown('scenery')).toBe(true));
  expect(card().dataset.behind).toBe('true');
  expect(ticked().textContent).not.toContain(NOTE);
});
