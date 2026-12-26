import { act, fireEvent, screen, within } from '@testing-library/react';

/** What browsers report when a tab goes to the background and returns. */
export function setVisibility(state: DocumentVisibilityState): void {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
  document.dispatchEvent(new Event('visibilitychange', { bubbles: true }));
}

/** The control of a list. What is chosen is its text. */
export const control = (name: string) => screen.getByRole('combobox', { name });
export const compareList = () => control('比較');

/** Opens a list, and gives what is in it. That of a phone is always there for a test. */
export function optionsOf(name: string): HTMLElement[] {
  const own = control(name);
  if (own instanceof HTMLSelectElement) return [...own.options];
  if (own.getAttribute('aria-expanded') !== 'true') fireEvent.click(own);
  return screen.getAllByRole('option');
}

/** As with the keyboard: the focus is on the control before anything is chosen. */
export function chooseIn(name: string, wanted: string): void {
  act(() => control(name).focus());
  const option = optionsOf(name).find(({ textContent }) => textContent === wanted);
  if (!option) throw new Error(`${wanted} is not offered`);
  if (option instanceof HTMLOptionElement) {
    fireEvent.change(control(name), { target: { value: option.value } });
  } else {
    fireEvent.click(option);
  }
}

export const compareWith = (name: string) => chooseIn('比較', name);

/** Opens the list of the homes in the menu at the side, and gives what is in it. */
export function homeLinks(): HTMLElement[] {
  const menu = within(screen.getByRole('navigation', { name: '住まい' }));
  const button = menu.getByRole('button');
  if (button.getAttribute('aria-expanded') !== 'true') fireEvent.click(button);
  return menu.getAllByRole('link');
}

export function homeLink(name: string): HTMLElement {
  const link = homeLinks().find(({ textContent }) => textContent?.startsWith(name));
  if (!link) throw new Error(`${name} is not in the list`);
  return link;
}
