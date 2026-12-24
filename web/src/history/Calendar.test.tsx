import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { formatFullDay, formatMonth } from '../format';
import { Calendar } from './Calendar';
import { type Kind, periodOf } from './period';

const LIMITS = { first: '2026-10-07', today: '2026-12-24' };

const choose = vi.fn();

function show(kind: Kind, date: string, limits: typeof LIMITS | { first: null; today: string }) {
  cleanup();
  choose.mockClear();
  render(<Calendar period={periodOf(kind, date)} limits={limits} onChoose={choose} />);
  return userEvent.setup();
}

const month = () => screen.getByRole('grid').querySelector('caption')?.textContent;
const day = (date: string) => screen.getByRole('button', { name: formatFullDay(date) });
const isOff = (button: HTMLElement) => button.getAttribute('aria-disabled') === 'true';
const chosen = () =>
  [...screen.getByRole('grid').querySelectorAll('td[aria-selected=true]')].map(({ textContent }) =>
    Number(textContent),
  );
const numbers = () =>
  screen.getAllByRole('row').map((row) => [...row.children].map(({ textContent }) => textContent));

it('has the weeks from Monday on, and always as many', async () => {
  const user = show('day', '2026-12-20', LIMITS);
  const [head, first, , , , , last] = numbers();
  expect(head).toEqual(['月', '火', '水', '木', '金', '土', '日']);
  expect(screen.getByRole('columnheader', { name: '月曜日' })).toBeDefined();
  expect(first).toEqual(['30', '1', '2', '3', '4', '5', '6']);
  expect(last).toEqual(['4', '5', '6', '7', '8', '9', '10']);
  await user.click(screen.getByRole('button', { name: '前の月' }));
  expect(numbers()).toHaveLength(7);
  expect(numbers()[1]?.[6]).toBe('1');
});

it('marks what is shown and the present day', () => {
  show('day', '2026-12-20', LIMITS);
  expect(chosen()).toEqual([20]);
  expect(day('2026-12-24').getAttribute('aria-current')).toBe('date');
  expect(day('2026-12-20').hasAttribute('aria-current')).toBe(false);
  // All of a week, also in the month beside.
  show('week', '2026-12-02', LIMITS);
  expect(chosen()).toEqual([30, 1, 2, 3, 4, 5, 6]);
});

it('goes to a day with one press, but only to one with data', async () => {
  const user = show('day', '2026-12-20', LIMITS);
  expect([isOff(day('2026-12-24')), isOff(day('2026-12-25'))]).toEqual([false, true]);
  await user.click(day('2026-12-25'));
  expect(choose).not.toHaveBeenCalled();
  await user.click(day('2026-11-30'));
  expect(choose.mock.calls).toEqual([['2026-11-30']]);
  show('day', '2026-10-20', LIMITS);
  expect([isOff(day('2026-10-07')), isOff(day('2026-10-06'))]).toEqual([false, true]);
  // As long as the first one is not known, there is no limit.
  show('day', '2026-10-20', { first: null, today: LIMITS.today });
  expect(isOff(day('2026-10-06'))).toBe(false);
});

it('moves by months within the limits', async () => {
  const user = show('day', '2026-12-20', LIMITS);
  const [previous, next] = ['前の月', '次の月'].map((name) => screen.getByRole('button', { name }));
  if (!previous || !next) throw new Error('missing');
  expect([month(), isOff(previous), isOff(next)]).toEqual([formatMonth('2026-12-01'), false, true]);
  await user.click(previous);
  await user.click(previous);
  expect([month(), isOff(previous), isOff(next)]).toEqual([formatMonth('2026-10-01'), true, false]);
  await user.click(previous);
  expect(month()).toBe(formatMonth('2026-10-01'));
  // What is chosen is still that day.
  expect(chosen()).toEqual([]);
});

it('is used with the keyboard', async () => {
  const user = show('day', '2026-12-16', LIMITS);
  day('2026-12-16').focus();
  const go = async (keys: string) => {
    await user.keyboard(keys);
    // The only one that Tab leads to.
    expect([...screen.getByRole('grid').querySelectorAll('[tabindex="0"]')]).toEqual([
      document.activeElement,
    ]);
    return document.activeElement?.getAttribute('aria-label');
  };
  expect(await go('{ArrowRight}')).toBe(formatFullDay('2026-12-17'));
  expect(await go('{ArrowLeft}{ArrowLeft}')).toBe(formatFullDay('2026-12-15'));
  expect(await go('{ArrowUp}')).toBe(formatFullDay('2026-12-08'));
  expect(await go('{ArrowDown}')).toBe(formatFullDay('2026-12-15'));
  expect(await go('{Home}')).toBe(formatFullDay('2026-12-14'));
  expect(await go('{End}')).toBe(formatFullDay('2026-12-20'));
  expect(await go('{PageUp}')).toBe(formatFullDay('2026-11-20'));
  expect(month()).toBe(formatMonth('2026-11-01'));
  // Up to the last and the first day.
  expect(await go('{PageDown}{ArrowDown}{ArrowDown}')).toBe(formatFullDay('2026-12-24'));
  expect(await go('{Shift>}{PageUp}{/Shift}')).toBe(formatFullDay('2026-10-07'));
  expect(choose).not.toHaveBeenCalled();
  await user.keyboard('{Enter}');
  expect(choose.mock.calls).toEqual([['2026-10-07']]);
});
