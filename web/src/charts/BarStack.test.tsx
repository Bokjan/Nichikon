import { act, fireEvent, render, screen } from '@testing-library/react';
import type { ComponentProps } from 'react';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { BarStack, type BarsOf, missingIn } from './BarStack';
import { PLOT } from './geometry';
import type { Bars } from './option';
import { useSwitches } from './switches';

// jsdom has no canvas. What a chart gets is all that is looked at here.
const { drawn } = vi.hoisted(() => ({ drawn: [] as Bars[] }));
vi.mock('./BarChart', () => ({
  default: (bars: Bars) => {
    drawn.push(bars);
    return null;
  },
}));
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
    scaleOf: () => ({ max: 2, interval: 1 }),
    write: String,
  },
];

/** Gives the same charts something else. */
let become: (change: Change) => void;
/** Ten places of 100 px each, of which eight have begun. */
type Change = Partial<ComponentProps<typeof BarStack>>;
async function show(change: Change = {}) {
  const stack = (change: Change) => (
    <>
      <BarStack
        axis="month"
        charts={CHARTS}
        count={10}
        first={0}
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
        canOpen={(index) => index >= 0 && index < 8}
        {...change}
      />
      <p>外</p>
    </>
  );
  await act(async () => {
    const { rerender } = render(stack(change));
    become = (change) => rerender(stack(change));
  });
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

  it('is told where the period itself has nothing, and not where only another one has nothing', async () => {
    const [chart] = CHARTS as [BarsOf];
    const pale = { color: '--grid', values: [null, 3, 3, null, 3], isPale: true } as const;
    await show({ charts: [{ ...chart, series: [...chart.series, pale] }] });
    const hatched = [...document.querySelectorAll<HTMLElement>('[class*=_missing_]')];
    // Two of ten places, after the first one.
    expect(hatched.map(({ style }) => style.left)).toEqual(['calc(10% + 2.6rem)']);
    expect(hatched[0]?.style.width).toBe('calc(20% - 0.8rem)');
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
    fireEvent.keyDown(surface, { key: 'ArrowLeft' });
    fireEvent.click(surface, { detail: 0 });
    expect(open.mock.calls).toEqual([[6]]);
  });

  it('looks as if it could click only where there is something behind', async () => {
    const surface = await show();
    const leads = (place: number) => {
      fireEvent.pointerMove(surface, { ...mouse, ...at(place) });
      return surface.hasAttribute('data-leads');
    };
    expect([leads(7.5), leads(8.5), leads(0.5), leads(-0.5)]).toEqual([true, false, true, false]);
    // Fingers enlarge the page here, wherever they are.
    expect(surface.hasAttribute('data-opens')).toBe(true);
    click(surface, 8.5);
    expect(open).not.toHaveBeenCalled();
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

  it('means the bars behind the values, once they stay there', async () => {
    const surface = await show();
    // Lies over them. Without it, the style sheet lets everything through.
    const cover = () => document.querySelector('[class*=_cover_]');
    const values = () => cover() as Element;
    fireEvent.pointerMove(surface, { ...mouse, ...at(2.5) });
    expect(shown()).toBe('読み 2');
    expect(cover()).toBeNull();
    tap(surface, 2.5);
    tap(values(), 4.5);
    expect(shown()).toBe('読み 4');
    fireEvent.pointerDown(values(), { ...finger, ...at(4.5) });
    fireEvent.pointerMove(values(), { ...finger, ...at(5.5) });
    fireEvent.pointerUp(values(), { ...finger, ...at(5.5) });
    expect(shown()).toBe('読み 5');
    tap(values(), 5.5);
    expect(shown()).toBeNull();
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

  it('has no menu when it stays, but the mouse has', async () => {
    const surface = await show();
    expect(fireEvent.contextMenu(surface)).toBe(true);
    fireEvent.pointerDown(surface, { ...finger, ...at(2.5) });
    expect(fireEvent.contextMenu(surface)).toBe(false);
    fireEvent.pointerUp(surface, { ...finger, ...at(2.5) });
    expect(fireEvent.contextMenu(surface)).toBe(true);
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

describe('another axis', () => {
  it('begins without what was selected in the last one', async () => {
    const surface = await show();
    fireEvent.pointerDown(surface, { ...finger, ...at(2.5) });
    fireEvent.pointerUp(surface, { ...finger, ...at(2.5) });
    expect([shown(), link() !== null]).toEqual(['読み 2', true]);
    become({ axis: 'another' });
    expect([shown(), link()]).toEqual([null, null]);
    expect(surface.getAttribute('aria-valuetext')).toBe('値 7');
    become({ axis: 'month' });
    expect([shown(), link()]).toEqual([null, null]);
    // Nor is there a link beside what the keyboard selects then.
    become({ axis: 'another' });
    fireEvent.keyDown(surface, { key: 'ArrowLeft' });
    expect([shown(), link()]).toEqual(['読み 6', null]);
    // It is the same element, and with it the canvases.
    expect(screen.getByRole('slider')).toBe(surface);
  });

  it('stays the same with new values', async () => {
    const surface = await show();
    fireEvent.pointerDown(surface, { ...finger, ...at(2.5) });
    become({ last: 6 });
    fireEvent.pointerUp(surface, { ...finger, ...at(2.5) });
    expect([shown(), link() !== null]).toEqual(['読み 2', true]);
  });

  it('does not go on with what a finger or the mouse began in the last one', async () => {
    const surface = await show();
    fireEvent.pointerDown(surface, { ...finger, ...at(2.5) });
    become({ axis: 'another' });
    fireEvent.pointerMove(surface, { ...finger, ...at(4.5) });
    fireEvent.pointerUp(surface, { ...finger, ...at(4.5) });
    expect(shown()).toBeNull();
    fireEvent.pointerDown(surface, { ...mouse, ...at(3.5) });
    become({ axis: 'month' });
    fireEvent.click(surface, { ...at(3.5), detail: 1 });
    expect(open).not.toHaveBeenCalled();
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
    expect(press('Escape')).toEqual([null, false]);
    expect(press('Escape'), 'is for somebody else').toEqual([null, true]);
  });

  it('does not hear new values again and again', async () => {
    const surface = await show();
    act(() => surface.focus());
    become({ last: 8 });
    expect(surface.getAttribute('aria-valuetext')).toBe('値 7');
    act(() => surface.blur());
    expect(surface.getAttribute('aria-valuetext')).toBe('値 8');
  });

  it('takes larger steps as well, and does not go before the first one', async () => {
    const surface = await show({ first: 1, page: 3 });
    fireEvent.keyDown(surface, { key: 'PageDown' });
    expect(shown()).toBe('読み 4');
    fireEvent.keyDown(surface, { key: 'Home' });
    expect(shown()).toBe('読み 1');
    fireEvent.keyDown(surface, { key: 'ArrowLeft' });
    expect(shown()).toBe('読み 1');
    expect(surface.getAttribute('aria-valuemin')).toBe('1');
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
    ).toEqual([
      { from: 0, to: 1 },
      // The other one is not known, in its half of these two.
      { from: 1.5, to: 2.5 },
    ]);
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

  it('is not marked before the first place that could have something', async () => {
    expect(missingIn(CHARTS[0]?.series ?? [], 2)).toEqual([{ from: 2, to: 3 }]);
    await show({ first: 3 });
    expect(lefts('[class*=missing]')).toEqual([]);
  });

  const bothWays = (up: (number | null)[], down: (number | null)[]): BarsOf[] => [
    {
      ...(CHARTS[0] as BarsOf),
      series: [
        { color: '--grid', values: up, side: 'up' },
        { color: '--grid', values: down, side: 'down' },
      ],
      scaleOf: () => ({ min: -1, max: 3, interval: 1 }),
    },
  ];

  it('is a line at 0 between the two directions', async () => {
    await show({ charts: bothWays([1], [1]) });
    // Three quarters of the way down the plot, of which the chart has 8 rem.
    expect(document.querySelector<HTMLElement>('[class*=zero]')?.style.top).toBe('6.5rem');
    become({});
    expect(document.querySelector('[class*=zero]')).toBeNull();
  });

  it('is marked only on the side of which nothing is known', async () => {
    expect(missingIn(bothWays([null, null, 1], [1, 1, null])[0]?.series ?? [])).toEqual([
      { from: 0, to: 2, side: 'up' },
      { from: 2, to: 3, side: 'down' },
    ]);
    await show({ charts: bothWays([null, 1], [1, null]) });
    const marks = [...document.querySelectorAll<HTMLElement>('[class*=missing]')];
    expect(marks.map(({ style }) => [style.top, style.bottom])).toEqual([
      ['0.5rem', 'calc(100% - 6.5rem)'],
      ['6.5rem', '0.5rem'],
    ]);
  });
});

describe('a bar that is cut off', () => {
  const charts: BarsOf[] = [
    {
      ...(CHARTS[0] as BarsOf),
      series: [
        { color: '--solar', values: [1, 9, 2, 1, 1, 1, 7, 1] },
        { color: '--house', values: [1, 8, 1, 1, 1, 1, 1, 1] },
      ],
      write: (value) => `${value}.0`,
    },
  ];
  const numbers = () =>
    [...document.querySelectorAll<HTMLElement>('[class*=_number_]')].map((number) => [
      number.textContent,
      number.hasAttribute('data-covered'),
    ]);

  it('has a break and its value, both of them if there are two', async () => {
    await show({ charts });
    expect(numbers()).toEqual([
      ['9.08.0', false],
      ['7.0', false],
    ]);
    const breaks = [...document.querySelectorAll<HTMLElement>('[class*=break]')];
    expect(breaks.map(({ style }) => style.width)).toEqual([
      'calc(10% - 0.4rem)',
      // Only one of two.
      'calc(5% - 0.2rem)',
    ]);
  });

  it('has its value below if it goes down', async () => {
    const [chart] = charts as [BarsOf];
    const series = [{ color: '--grid', values: [9], side: 'down' } as const];
    await show({
      charts: [{ ...chart, series, scaleOf: () => ({ min: -2, max: 1, interval: 1 }) }],
    });
    const number = document.querySelector('[class*=_number_]');
    expect(number?.parentElement?.dataset.side).toBe('down');
  });

  it('does not show a part of its value beside those of the selected one', async () => {
    const surface = await show({ charts });
    fireEvent.pointerMove(surface, { ...mouse, ...at(2.5) });
    expect(numbers().map(([, isCovered]) => isCovered)).toEqual([true, true]);
  });
});

const SWITCHED: BarsOf[] = [
  {
    keys: [
      { place: 'sold', name: '売電', side: 'up' },
      { place: 'grid', name: '買電', side: 'down' },
    ],
    pale: { place: 'grid', name: '前月' },
    unit: 'kWh',
    height: 9,
    series: [
      { color: '--sold', values: [1, 2], side: 'up' },
      { color: '--grid', values: [3, 9], side: 'down' },
      { color: '--sold', values: [1, 1], side: 'up', isPale: true },
      { color: '--grid', values: [1, 1], side: 'down', isPale: true },
    ],
    // The highest value of what is visible.
    scaleOf: ({ has, side }) => ({
      ...{ min: side === 'up' ? 0 : -4, max: side === 'down' ? 0 : 2, interval: 1 },
      ...(has.filter(Boolean).length === 1 && { min: -10 }),
    }),
    write: String,
  },
];
function Switched() {
  return (
    <BarStack
      axis="month"
      {...{ charts: SWITCHED, count: 10, first: 0, last: 1, lines: [], left: 3, present: null }}
      switches={useSwitches()}
      label="日ごとの値"
      help="キー"
      page={7}
      describe={(index) => `値 ${index}`}
      readout={(index) => `読み ${index}`}
      open={open}
      canOpen={() => true}
    />
  );
}

describe('the keys of a legend', () => {
  const key = (name: string) => screen.getByRole('button', { name: `${name}を表示` });
  const seen = () => {
    const { series, scale } = drawn.at(-1) as Bars;
    return [series.map(({ color, isPale }) => `${color}${isPale ? ' pale' : ''}`), scale.min];
  };

  beforeEach(async () => {
    await act(async () => {
      render(<Switched />);
    });
  });

  it('take away their own bars, and the scale fits what is left', () => {
    expect(seen()).toEqual([['--sold', '--grid', '--sold pale', '--grid pale'], -4]);
    fireEvent.click(key('売電'));
    expect(seen()).toEqual([['--grid', '--grid pale'], -4]);
    // One value was cut off, and is not any more.
    expect(document.querySelectorAll('[class*=_number_]')).toHaveLength(1);
    fireEvent.click(key('前月'));
    expect(seen()).toEqual([['--grid'], -10]);
    expect(document.querySelectorAll('[class*=_number_]')).toHaveLength(0);
    expect(key('買電').getAttribute('aria-disabled')).toBe('true');
    fireEvent.click(key('買電'));
    expect(seen()).toEqual([['--grid'], -10]);
  });

  it('select no bar and open none', () => {
    fireEvent.pointerDown(key('売電'), { ...finger, ...at(1.5) });
    fireEvent.pointerUp(key('売電'), { ...finger, ...at(1.5) });
    fireEvent.click(key('売電'), { ...at(1.5), detail: 1 });
    expect(shown()).toBeNull();
    expect(open).not.toHaveBeenCalled();
  });
});
