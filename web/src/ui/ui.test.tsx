import { fireEvent, render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { Notes } from './Notes';
import { Segments } from './Segments';

const OPTIONS = [
  { value: 'day', name: '日' },
  { value: 'week', name: '週' },
] as const;

it('tells which segment is chosen, and calls only for another one', () => {
  const choose = vi.fn();
  render(<Segments legend="期間の種類" options={OPTIONS} value="day" onChoose={choose} />);
  expect(screen.getByRole('group', { name: '期間の種類' })).toBeDefined();
  const [day, week] = screen.getAllByRole('button');
  expect([day, week].map((one) => one?.getAttribute('aria-pressed'))).toEqual(['true', 'false']);
  if (!day || !week) throw new Error('missing');
  fireEvent.click(day);
  expect(choose).not.toHaveBeenCalled();
  fireEvent.click(week);
  expect(choose.mock.calls).toEqual([['week']]);
});

it('shows a single note, and folds several of them behind what they have in common', () => {
  const show = (...notes: string[]) => <Notes notes={notes} summary="理由があります" sign="＊" />;
  const { container, rerender } = render(show());
  expect(container.textContent).toBe('');
  rerender(show('交換しました。'));
  expect(container.textContent).toBe('＊交換しました。');
  expect(container.querySelector('details')).toBeNull();
  rerender(show('交換しました。', '途切れました。'));
  const details = container.querySelector('details');
  expect(details?.open).toBe(false);
  expect(details?.querySelector('summary')?.textContent).toBe('＊理由があります（2件）');
  expect(screen.getAllByRole('listitem', { hidden: true }).map((one) => one.textContent)).toEqual([
    '交換しました。',
    '途切れました。',
  ]);
});
