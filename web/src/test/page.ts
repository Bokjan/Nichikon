import { fireEvent, screen } from '@testing-library/react';
/** What browsers report when a tab goes to the background and returns. */
export function setVisibility(state: DocumentVisibilityState): void {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
  document.dispatchEvent(new Event('visibilitychange', { bubbles: true }));
}

/** The list of the periods to compare with. */
export const compareList = () => screen.getByRole<HTMLSelectElement>('combobox', { name: '比較' });

/** As with the keyboard: the focus is on the list before anything is chosen. */
export function compareWith(name: string): void {
  const option = [...compareList().options].find(({ textContent }) => textContent === name);
  if (!option) throw new Error(`${name} is not offered`);
  compareList().focus();
  fireEvent.change(compareList(), { target: { value: option.value } });
}
