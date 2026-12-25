import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { Sheet } from '../layout/Sheet';
import { Select } from './Select';

const OPTIONS = [
  { value: '', name: 'なし' },
  { value: 'before', name: '前月' },
  { value: 'year', name: '前年の同じ月' },
];

afterEach(() => vi.unstubAllGlobals());

const chosen = vi.fn();

function Choice() {
  const [value, setValue] = useState('');
  const choose = (value: string) => {
    chosen(value);
    setValue(value);
  };
  return <Select name="比較" options={OPTIONS} value={value} onChoose={choose} />;
}

function show(content = <Choice />) {
  chosen.mockClear();
  render(
    <>
      {content}
      <button type="button">次</button>
    </>,
  );
  return userEvent.setup();
}

const control = () => screen.getByRole('combobox', { name: '比較' });
const options = () => screen.queryAllByRole('option');
const isOpen = () => {
  const isOpen = screen.queryByRole('listbox', { name: '比較' }) !== null;
  expect(control().getAttribute('aria-expanded')).toBe(String(isOpen));
  return isOpen;
};
/** The option that a screen reader reads, and that is filled. */
const active = () => {
  const id = control().getAttribute('aria-activedescendant');
  const option = id === null ? null : document.getElementById(id);
  expect(options().filter((option) => 'active' in option.dataset)).toEqual(option ? [option] : []);
  return option?.textContent ?? null;
};

it('opens a list with the mouse, and marks what is chosen', async () => {
  const user = show();
  expect([isOpen(), control().textContent, 'set' in control().dataset]).toEqual([
    false,
    'なし',
    false,
  ]);
  await user.click(control());
  expect(options().map((option) => option.textContent)).toEqual(['なし', '前月', '前年の同じ月']);
  expect(options().map((option) => option.getAttribute('aria-selected'))).toEqual([
    'true',
    'false',
    'false',
  ]);
  expect(options().map((option) => option.querySelector('svg') !== null)).toEqual([
    true,
    false,
    false,
  ]);
  await user.click(options()[1] as HTMLElement);
  expect(isOpen()).toBe(false);
  expect(chosen.mock.calls).toEqual([['before']]);
  expect([control().textContent, 'set' in control().dataset]).toEqual(['前月', true]);
  expect(document.activeElement).toBe(control());
  // The same once more changes nothing.
  await user.click(control());
  await user.click(options()[1] as HTMLElement);
  expect(chosen).toHaveBeenCalledTimes(1);
});

it('is used with the keyboard', async () => {
  const user = show();
  await user.tab();
  expect(document.activeElement).toBe(control());
  await user.keyboard('{ArrowDown}');
  expect([isOpen(), active()]).toEqual([true, 'なし']);
  await user.keyboard('{ArrowUp}');
  expect(active()).toBe('なし');
  await user.keyboard('{ArrowDown}');
  expect(active()).toBe('前月');
  await user.keyboard('{End}{ArrowDown}');
  expect(active()).toBe('前年の同じ月');
  await user.keyboard('{Home}');
  expect(active()).toBe('なし');
  await user.keyboard('前');
  expect(active()).toBe('前月');
  expect(chosen).not.toHaveBeenCalled();
  await user.keyboard('{Enter}');
  expect([isOpen(), chosen.mock.calls]).toEqual([false, [['before']]]);
  await user.keyboard(' {ArrowDown} ');
  expect([isOpen(), chosen.mock.calls.at(-1)]).toEqual([false, ['year']]);
  // As with the list of a browser, the focus goes on and takes the choice with it.
  await user.keyboard('{Enter}{Home}{Tab}');
  expect([isOpen(), chosen.mock.calls.at(-1)]).toEqual([false, ['']]);
  expect(document.activeElement).toBe(screen.getByRole('button', { name: '次' }));
});

it('goes on without what would open something', async () => {
  const options = [...OPTIONS, { value: 'another', name: '月を選ぶ…', isAction: true }];
  const user = show(<Select name="比較" options={options} value="" onChoose={chosen} />);
  await user.tab();
  await user.keyboard('{End}');
  expect(active()).toBe('月を選ぶ…');
  await user.keyboard('{Tab}');
  expect([isOpen(), chosen.mock.calls]).toEqual([false, []]);
  expect(document.activeElement).toBe(screen.getByRole('button', { name: '次' }));
  control().focus();
  await user.keyboard('{End}{Enter}');
  expect([isOpen(), chosen.mock.calls]).toEqual([false, [['another']]]);
  expect(control().textContent).toBe('なし');
});

it('finds what is typed', async () => {
  const months = Array.from({ length: 12 }, (_, index) => {
    const value = String(index + 1);
    return { value, name: `${value}月` };
  });
  const user = show(<Select isField name="比較" options={months} value="1" onChoose={chosen} />);
  const now = vi.spyOn(Date, 'now');
  let time = 1000;
  const type = async (text: string, pause = 100) => {
    for (const key of text) {
      time += pause;
      now.mockReturnValue(time);
      await user.keyboard(key);
    }
    return active();
  };
  control().focus();
  expect(await type('12')).toBe('12月');
  time += 1000;
  expect(await type('2')).toBe('2月');
  time += 1000;
  expect(await type('11')).toBe('11月');
  // Slowly, each key is one of its own, and the same one goes on to the next.
  time += 1000;
  expect(await type('1', 600)).toBe('12月');
  expect(await type('1', 600)).toBe('1月');
  expect(await type('1', 600)).toBe('10月');
  expect(await type('12', 600)).toBe('2月');
  // Nothing begins with that.
  time += 1000;
  expect(await type('34')).toBe('3月');
});

it('closes without a choice', async () => {
  const user = show();
  await user.click(control());
  await user.keyboard('{ArrowDown}{Escape}');
  expect(isOpen()).toBe(false);
  expect(document.activeElement).toBe(control());
  for (const away of [
    () => user.click(control()),
    () => user.click(document.body),
    () => fireEvent.scroll(document),
    () => fireEvent(window, new Event('resize')),
  ]) {
    if (!isOpen()) await user.click(control());
    expect(isOpen()).toBe(true);
    // Its own does nothing.
    fireEvent.scroll(screen.getByRole('listbox'));
    expect(isOpen()).toBe(true);
    await away();
    expect(isOpen()).toBe(false);
  }
  expect(chosen).not.toHaveBeenCalled();
});

it('closes before the dialog that it is in', async () => {
  const user = show(
    <Sheet title="月を選ぶ" button="開く">
      {() => <Choice />}
    </Sheet>,
  );
  await user.click(screen.getByRole('button', { name: '開く' }));
  await user.click(control());
  // So does a press beside it.
  const dialog = screen.getByRole('dialog');
  const pressBeside = () => {
    fireEvent.pointerDown(dialog);
    fireEvent.click(dialog);
  };
  pressBeside();
  expect([isOpen(), screen.queryByRole('dialog')]).toEqual([false, dialog]);
  await user.click(control());
  // Without this, the browser closes the dialog.
  expect(fireEvent.keyDown(control(), { key: 'Escape' })).toBe(false);
  expect(isOpen()).toBe(false);
  expect(fireEvent.keyDown(control(), { key: 'Escape' })).toBe(true);
  pressBeside();
  expect(screen.queryByRole('dialog')).toBeNull();
});

it('is the one of the system on a phone', () => {
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  show();
  const select = control() as HTMLSelectElement;
  expect([select.tagName, select.value]).toEqual(['SELECT', '']);
  fireEvent.change(select, { target: { value: 'year' } });
  expect(chosen.mock.calls).toEqual([['year']]);
  expect([select.value, 'set' in select.dataset]).toEqual(['year', true]);
});
