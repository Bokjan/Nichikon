import { act, fireEvent, render, screen } from '@testing-library/react';
import type { ComponentProps } from 'react';
import { expect, it, vi } from 'vitest';
import { PLOT } from './geometry';
import { Probe } from './Probe';
import { useZoom } from './useZoom';

/** Charts, with the zoom that belongs to them. */
function Charts({ last, ...change }: Partial<ComponentProps<typeof Probe>> & { last: number }) {
  const zoom = useZoom('today');
  const { length = 1440 } = change;
  return (
    <Probe
      label="時刻"
      length={length}
      view={zoom.span ?? { from: 0, to: length }}
      zoom={zoom}
      stepMinutes={1}
      first={60}
      last={last}
      bottom={1.5}
      describe={(index) => `値 ${index}`}
      readout={(index) => `読み ${index}`}
      longestSpan="00:00～00:00"
      spanText={({ from, to }) => `${from}～${to}`}
      {...change}
    >
      {(index) => <p>図 {String(index)}</p>}
    </Probe>
  );
}

function show(change: Partial<ComponentProps<typeof Probe>> = {}) {
  const probe = (last: number) => <Charts last={last} {...change} />;
  const { rerender } = render(probe(720));
  const surface = screen.getByRole('slider', { name: '時刻' });
  vi.spyOn(surface, 'getBoundingClientRect').mockReturnValue({
    left: 100,
    // A pixel is a minute.
    width: 1440 + (PLOT.left + PLOT.right) * 16,
  } as DOMRect);
  const at = (minute: number) => ({ clientX: 100 + PLOT.left * 16 + minute });
  return { surface, at, measure: (last: number) => rerender(probe(last)) };
}

const shown = () => screen.queryByText(/^読み/)?.textContent ?? null;

it('shows the values where the mouse or the finger is', () => {
  const { surface, at } = show();
  expect(shown()).toBeNull();
  fireEvent.pointerMove(surface, at(300));
  expect(shown()).toBe('読み 300');
  expect(screen.getByText('図 300')).toBeDefined();
  fireEvent.pointerLeave(surface);
  expect(shown()).toBeNull();

  fireEvent.pointerDown(surface, at(400));
  expect(shown()).toBe('読み 400');
  // The browser scrolls the page with this finger from now on.
  fireEvent.pointerCancel(surface);
  expect(shown()).toBeNull();
});

it('stays where something was measured', () => {
  const { surface, at } = show();
  fireEvent.pointerMove(surface, at(1300));
  expect(shown()).toBe('読み 720');
  fireEvent.pointerMove(surface, at(-20));
  expect(shown()).toBe('読み 60');
});

it('is used with the keyboard as well, and says the values', () => {
  const { surface } = show();
  expect(surface.getAttribute('aria-valuetext')).toBe('値 720');
  const press = (key: string) => {
    const isDefault = fireEvent.keyDown(surface, { key });
    return [shown(), isDefault];
  };
  expect(press('ArrowLeft')).toEqual(['読み 710', false]);
  expect(press('PageDown')).toEqual(['読み 650', false]);
  expect(press('Home')).toEqual(['読み 60', false]);
  expect(press('ArrowLeft')).toEqual(['読み 60', false]);
  expect(press('End')).toEqual(['読み 720', false]);
  expect(surface.getAttribute('aria-valuenow')).toBe('720');
  expect(press('Escape')).toEqual([null, false]);
  expect(press('Escape'), 'is for somebody else').toEqual([null, true]);
  // The way out.
  expect(press('Tab')).toEqual([null, true]);
});

it('says nothing new to a screen reader as long as the user does nothing', () => {
  const { surface, at, measure } = show();
  const said = () => surface.getAttribute('aria-valuetext');
  measure(721);
  expect(said()).toBe('値 721');
  fireEvent.pointerMove(surface, at(300));
  fireEvent.pointerLeave(surface);
  expect(said()).toBe('値 721');
  act(() => surface.focus());
  measure(722);
  expect(said()).toBe('値 721');
  // It goes on from what was said.
  fireEvent.keyDown(surface, { key: 'ArrowLeft' });
  expect(said()).toBe('値 711');
  fireEvent.keyDown(surface, { key: 'Escape' });
  fireEvent.pointerMove(surface, at(300));
  fireEvent.pointerLeave(surface);
  measure(723);
  expect(said()).toBe('値 300');
  act(() => surface.blur());
  expect(said()).toBe('値 723');
});

it('selects the hour under the pointer, all of which an average stands for', () => {
  const { surface, at } = show({ stepMinutes: 60, isSpan: true, first: 0, last: 23 * 60 });
  for (const [minute, hour] of [
    [60, 1],
    [119, 1],
    [120, 2],
  ] as const) {
    fireEvent.pointerMove(surface, at(minute));
    expect(shown()).toBe(`読み ${hour}`);
  }
  // Ten minutes would lead nowhere.
  fireEvent.keyDown(surface, { key: 'ArrowRight' });
  expect(shown()).toBe('読み 3');
});

it('goes faster over a week', () => {
  const { surface } = show({ length: 7 * 1440, stepMinutes: 15, first: 0, last: 671 * 15 });
  const press = (key: string) => {
    fireEvent.keyDown(surface, { key });
    return shown();
  };
  expect(press('ArrowLeft')).toBe('読み 667');
  expect(press('PageDown')).toBe('読み 571');
});

it('does not move zoomed charts to where nothing was measured', () => {
  const { surface } = show({ children: () => null });
  const press = (key: string) => fireEvent.keyDown(surface, { key });
  press('End');
  // Down to a quarter of an hour, with the last value in the middle.
  for (let i = 0; i < 8; i++) press('+');
  const cursor = () => document.querySelector<HTMLElement>('[class*=cursor]')?.style.left;
  const before = cursor();
  expect(before).toMatch(/%/);
  press('PageUp');
  expect(cursor()).toBe(before);
});
