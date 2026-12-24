import { act, fireEvent, render, screen } from '@testing-library/react';
import type { ComponentProps } from 'react';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { BarStack, type BarsOf, missingIn } from './BarStack';
import { PLOT } from './geometry';

// jsdom has no canvas.
vi.mock('./BarChart', () => ({ default: () => null }));
beforeAll(async () => {
  await import('./BarChart');
});

const open = vi.fn();
const CHARTS: BarsOf[] = [
  {
    keys: [{ place: 'grid', name: '買電' }],
    unit: 'kWh',
    height: 9,
    series: [{ color: '--grid', values: [1, null, null, 0, 2] }],
    scale: { max: 2, interval: 1 },
  },
];

/** Ten places of 100 px each, of which eight have begun. */
async function show(change: Partial<ComponentProps<typeof BarStack>> = {}) {
  await act(async () =>
    render(
      <>
        <BarStack
          charts={CHARTS}
          count={10}
          last={7}
          lines={[]}
          left={3}
          present={8}
          label="日ごとの値"
          help="キー"
          page={7}
          describe={(index) => `値 ${index}`}
          readout={(index, isHeld) => (
            <>
              読み {index}
              {isHeld && <button type="button">入り口</button>}
            </>
          )}
          open={open}
          {...change}
        />
        <p>外</p>
      </>,
    ),
  );
  const surface = screen.getByRole('slider', { name: '日ごとの値' });
  vi.spyOn(surface, 'getBoundingClientRect').mockReturnValue({
    left: 20,
    width: 1000 + (3 + PLOT.right) * 16,
  } as DOMRect);
  return surface;
}

const at = (place: number) => ({ clientX: 20 + 3 * 16 + place * 100 });
const shown = () => /読み \d/.exec(document.body.textContent ?? '')?.[0] ?? null;
const link = () => screen.queryByText('入り口');
const mouse = { pointerType: 'mouse', isPrimary: true };
const finger = { pointerType: 'touch', isPrimary: true };

beforeEach(() => {
  open.mockReset();
});

describe('the mouse', () => {
  const click = (surface: Element, from: number, to = from, init = {}) => {
    fireEvent.pointerDown(surface, { ...mouse, ...at(from) });
    fireEvent.pointerUp(surface, { ...mouse, ...at(to) });
    fireEvent.click(surface, { ...at(to), detail: 1, ...init });
  };

  it('shows the values of the place where it is, as long as it is there', async () => {
    const surface = await show();
    expect(shown()).toBeNull();
    fireEvent.pointerMove(surface, { ...mouse, ...at(2.01) });
    expect(shown()).toBe('読み 2');
    fireEvent.pointerMove(surface, { ...mouse, ...at(2.99) });
    expect(shown()).toBe('読み 2');
    expect(link()).toBeNull();
    // Where nothing has begun yet, the last one stays.
    fireEvent.pointerMove(surface, { ...mouse, ...at(9.5) });
    expect(shown()).toBe('読み 7');
    fireEvent.pointerLeave(surface, mouse);
    expect(shown()).toBeNull();
  });

  it('has the values beside the place, and not over it', async () => {
    const surface = await show();
    const beside = () => {
      const overlay = document.querySelector<HTMLElement>('[data-side]');
      return [overlay?.dataset.side, overlay?.style.getPropertyValue('--at')];
    };
    fireEvent.pointerMove(surface, { ...mouse, ...at(2.5) });
    expect(beside()).toEqual(['right', expect.stringMatching(/\* 0.3\d*\)$/)]);
    fireEvent.pointerMove(surface, { ...mouse, ...at(6.5) });
    expect(beside()).toEqual(['left', expect.stringMatching(/\* 0.6\)$/)]);
  });

  it('opens what is behind the bar that is clicked, and nothing else', async () => {
    const surface = await show();
    click(surface, 3.5);
    expect(open.mock.calls).toEqual([[3]]);
    // Moved to another one, beside the plot, or for the browser.
    click(surface, 3.5, 4.5);
    click(surface, -0.2);
    click(surface, 10.1);
    click(surface, 3.5, 3.5, { metaKey: true });
    expect(open).toHaveBeenCalledTimes(1);
  });

  it('opens the bar that is read if a program clicks', async () => {
    const surface = await show();
    fireEvent.keyDown(surface, { key: 'Home' });
    fireEvent.click(surface, { detail: 0 });
    expect(open.mock.calls).toEqual([[0]]);
  });
});

describe('a finger', () => {
  const tap = (surface: Element, place: number) => {
    fireEvent.pointerDown(surface, { ...finger, ...at(place) });
    fireEvent.pointerUp(surface, { ...finger, ...at(place) });
    fireEvent.pointerLeave(surface, finger);
    fireEvent.click(surface, { ...at(place), detail: 1 });
  };

  it('leaves the values there with a way to what is behind, and does not open it', async () => {
    const surface = await show();
    tap(surface, 2.5);
    expect(shown()).toBe('読み 2');
    expect(link()).not.toBeNull();
    expect(open).not.toHaveBeenCalled();
    // The link may take the focus.
    fireEvent.pointerDown(link() as Element, finger);
    fireEvent.blur(surface);
    expect(link()).not.toBeNull();
  });

  it('puts them away with a second tap on the same bar, or outside', async () => {
    const surface = await show();
    tap(surface, 2.5);
    tap(surface, 2.2);
    expect(shown()).toBeNull();
    tap(surface, 2.5);
    tap(surface, 4.5);
    expect(shown()).toBe('読み 4');
    fireEvent.pointerDown(screen.getByText('外'), finger);
    expect(shown()).toBeNull();
  });

  it('slides over the bars', async () => {
    const surface = await show();
    fireEvent.pointerDown(surface, { ...finger, ...at(2.5) });
    fireEvent.pointerMove(surface, { ...finger, ...at(5.5) });
    expect(shown()).toBe('読み 5');
    // Back to where it began, which is not a tap any more.
    fireEvent.pointerMove(surface, { ...finger, ...at(2.5) });
    fireEvent.pointerUp(surface, { ...finger, ...at(2.5) });
    expect(shown()).toBe('読み 2');
    // Nor is it if it goes away from the bar that is there already, and returns.
    fireEvent.pointerDown(surface, { ...finger, ...at(2.5) });
    fireEvent.pointerMove(surface, { ...finger, ...at(5.5) });
    fireEvent.pointerMove(surface, { ...finger, ...at(2.5) });
    fireEvent.pointerUp(surface, { ...finger, ...at(2.5) });
    expect(shown()).toBe('読み 2');
    // Without touching, there is nothing to follow, as with a pen in the air.
    fireEvent.pointerMove(surface, { pointerType: 'pen', isPrimary: true, ...at(6.5) });
    expect(shown()).toBe('読み 2');
  });

  it('that scrolls the page changes nothing', async () => {
    const surface = await show();
    const scroll = () => {
      fireEvent.pointerDown(surface, { ...finger, ...at(6.5) });
      fireEvent.pointerCancel(surface, finger);
      fireEvent.pointerLeave(surface, finger);
    };
    scroll();
    expect(shown()).toBeNull();
    tap(surface, 2.5);
    scroll();
    expect(shown()).toBe('読み 2');
  });

  it('that comes second does not matter', async () => {
    const surface = await show();
    tap(surface, 2.5);
    fireEvent.pointerDown(surface, { pointerType: 'touch', isPrimary: false, ...at(6.5) });
    fireEvent.pointerMove(surface, { pointerType: 'touch', isPrimary: false, ...at(5.5) });
    expect(shown()).toBe('読み 2');
  });

  it('gives way to the mouse', async () => {
    const surface = await show();
    tap(surface, 2.5);
    fireEvent.pointerMove(surface, { ...mouse, ...at(3.5) });
    expect([shown(), link()]).toEqual(['読み 3', null]);
  });
});

describe('the keyboard', () => {
  it('goes from bar to bar, and opens one', async () => {
    const surface = await show();
    const press = (key: string, init = {}) => {
      const isDefault = fireEvent.keyDown(surface, { key, ...init });
      return [shown(), isDefault];
    };
    expect(surface.getAttribute('aria-valuetext')).toBe('値 7');
    expect(press('ArrowLeft')).toEqual(['読み 6', false]);
    expect(press('ArrowDown')).toEqual(['読み 5', false]);
    expect(press('ArrowUp')).toEqual(['読み 6', false]);
    expect(press('PageDown')).toEqual(['読み 0', false]);
    expect(press('ArrowRight')).toEqual(['読み 1', false]);
    expect(press('PageUp')).toEqual(['読み 7', false]);
    expect(press('ArrowRight')).toEqual(['読み 7', false]);
    expect(press('Home')).toEqual(['読み 0', false]);
    expect(surface.getAttribute('aria-valuenow')).toBe('0');
    expect(press('End')).toEqual(['読み 7', false]);
    expect([surface.getAttribute('aria-valuemin'), surface.getAttribute('aria-valuemax')]).toEqual([
      '0',
      '7',
    ]);
    // Those are for the browser.
    expect(press('ArrowLeft', { altKey: true })).toEqual(['読み 7', true]);
    expect(press('+')).toEqual(['読み 7', true]);
    press('ArrowLeft');
    expect(press('Enter')).toEqual(['読み 6', false]);
    expect(open.mock.calls).toEqual([[6]]);
    expect(press('Escape')).toEqual([null, true]);
  });

  it('puts the values away when it leaves', async () => {
    const surface = await show();
    act(() => surface.focus());
    fireEvent.keyDown(surface, { key: 'Home' });
    act(() => surface.blur());
    expect(shown()).toBeNull();
    expect(surface.getAttribute('aria-valuetext')).toBe('値 7');
  });
});

describe('what is not a bar', () => {
  const lefts = (selector: string) =>
    [...document.querySelectorAll<HTMLElement>(selector)].map(({ style }) => style.left);

  it('is marked where nothing is known, but not where it is 0 or still to come', async () => {
    expect(missingIn(CHARTS[0]?.series ?? [])).toEqual([{ from: 1, to: 3 }]);
    // One of two that is known is something.
    expect(
      missingIn([
        { color: '--solar', values: [null, 1, null] },
        { color: '--house', values: [null, null, 0] },
      ]),
    ).toEqual([{ from: 0, to: 1 }]);
    await show();
    expect(lefts('[class*=missing]')).toEqual(['calc(10% + 2.6rem)']);
  });

  it('is the line at the present time, if there is more to come', async () => {
    await show();
    expect(screen.getByText('今').style.left).toBe('calc(80% - 0.2rem)');
  });

  it('is not there if there is not', async () => {
    await show({ present: null });
    expect(screen.queryByText('今')).toBeNull();
  });
});
