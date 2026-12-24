import { fireEvent, render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { Notes } from './Notes';
import { Segments } from './Segments';
import { Select } from './Select';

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

it('has the name of a list, and marks what is not the usual choice', () => {
  const choose = vi.fn();
  const list = (value: string) => (
    <Select name="比較" options={OPTIONS} value={value} onChoose={choose} />
  );
  const { rerender } = render(list('day'));
  const select = screen.getByRole<HTMLSelectElement>('combobox', { name: '比較' });
  expect([select.value, 'set' in select.dataset]).toEqual(['day', false]);
  fireEvent.change(select, { target: { value: 'week' } });
  expect(choose.mock.calls).toEqual([['week']]);
  rerender(list('week'));
  expect([select.value, 'set' in select.dataset]).toEqual(['week', true]);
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
  expect(details?.querySelector('summary')?.textContent).toBe('＊理由があります');
  expect(screen.getAllByRole('listitem', { hidden: true }).map((one) => one.textContent)).toEqual([
    '交換しました。',
    '途切れました。',
  ]);
});
