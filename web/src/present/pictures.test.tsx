import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Reading } from '../api/client';
import { reading } from '../test/eventSource';
import { FlowCard } from './FlowCard';
import { type Large, PICTURES, pictureOf } from './pictures';

const KEY = 'nichikon.picture';
const LARGE: Large = {
  highest: { day: '2026-12-24', solar: 4380, house: 3020 },
  estimate: { kind: 'full', minutes: 120 },
};
const SCHEDULE = {
  ...{ charge_start: '01:00', charge_stop: '01:01' },
  ...{ discharge_start: '01:02', discharge_stop: '00:50' },
};

beforeEach(() => {
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
});

type Shown = Partial<Reading> | null;
function show(change: Shown = {}, { isStale = false, large = false } = {}) {
  return (
    <FlowCard
      reading={change && reading(change)}
      isStale={isStale}
      {...(large && { large: LARGE })}
    />
  );
}

/** Opens the card with a picture that was chosen before, and waits for its code. */
async function open(id: string, ...given: Parameters<typeof show>) {
  localStorage.setItem(KEY, id);
  const result = render(show(...given));
  await act(() => pictureOf(id).load?.());
  await act(async () => {});
  return result;
}

const card = () => screen.getByRole('region', { name: '電力の流れ' });
const button = () => screen.getByRole('button', { name: '図を切り替える' });
const text = () => card().textContent?.replace(/\s+/g, ' ') ?? '';
const isMerged = () => card().querySelector('[data-side]') !== null;

/** What a screen reader gets, without the choice of the picture. */
function spoken(): string {
  const copy = card().cloneNode(true) as HTMLElement;
  for (const other of copy.querySelectorAll('[aria-hidden], button, dialog')) other.remove();
  return copy.textContent?.replace(/\s+/g, ' ') ?? '';
}

describe('the choice of the picture', () => {
  const choose = async (name: RegExp) => {
    act(() => button().focus());
    fireEvent.click(button());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name }));
    await act(() => import('./Merged'));
    await act(async () => {});
  };

  it('begins with the first one, and changes at once and for the next time', async () => {
    const { unmount } = render(show());
    expect(isMerged()).toBe(false);
    await choose(/^合流/);
    expect(isMerged()).toBe(true);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement).toBe(button());
    expect(localStorage.getItem(KEY)).toBe('merged');
    unmount();
    render(show());
    await act(async () => {});
    expect(isMerged()).toBe(true);
    await choose(/^標準/);
    expect(isMerged()).toBe(false);
  });

  it('says which one is shown, and what each of them is', async () => {
    await open('merged');
    fireEvent.click(button());
    const dialog = within(screen.getByRole('dialog', { name: '図の切り替え' }));
    const choices = dialog.getAllByRole('button').slice(0, -1);
    expect(choices.map((choice) => choice.getAttribute('aria-pressed'))).toEqual(['false', 'true']);
    expect(choices.map((choice) => choice.textContent)).toEqual(
      PICTURES.map(({ name, about }) => name + about),
    );
    expect(document.activeElement).toBe(choices[1]);
  });

  it('is the first one if that of the browser is not known', async () => {
    await open('from another version');
    expect(isMerged()).toBe(false);
    expect(new Set(PICTURES.map(({ id }) => id)).size).toBe(PICTURES.length);
  });

  it('works as long as the page is open where nothing can be stored', async () => {
    const refuse = () => {
      throw new DOMException('refused', 'SecurityError');
    };
    const get = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(refuse);
    const set = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(refuse);
    render(show());
    expect(isMerged()).toBe(false);
    await choose(/^合流/);
    expect(isMerged()).toBe(true);
    get.mockRestore();
    set.mockRestore();
    await choose(/^標準/);
    expect(isMerged()).toBe(false);
    expect(localStorage.getItem(KEY)).toBe('standard');
  });

  it('follows another tab', async () => {
    await open('standard');
    localStorage.setItem(KEY, 'merged');
    await act(async () => void window.dispatchEvent(new StorageEvent('storage', { key: KEY })));
    expect(isMerged()).toBe(true);
  });
});

const NOTHING_KNOWN = {
  ...{ pv_power_w: null, grid_power_w: null, house_power_w: null, battery_power_w: null },
  ...{ soc_percent: null, operating_state: null, operation_mode: null, output_restrained: null },
};
const STATES: [string, Shown, { isStale?: boolean }][] = [
  ['by day', { grid_power_w: 750, schedule: SCHEDULE }, {}],
  ['at night', { pv_power_w: 0, battery_power_w: -430, operating_state: 'discharging' }, {}],
  ['at a restraint', { output_restrained: true }, {}],
  [
    'when nothing flows',
    { pv_power_w: 0, grid_power_w: -4, battery_power_w: 0, house_power_w: -3 },
    {},
  ],
  ['when nothing is known', NOTHING_KNOWN, {}],
  ['before the first reading', null, {}],
  ['when the values are old', {}, { isStale: true }],
];

describe.each(PICTURES.map(({ id }) => id))('the picture %s', (id) => {
  it.each(STATES)('says the same as the first one %s', async (_, change, look) => {
    for (const large of [false, true]) {
      const first = await open(PICTURES[0].id, change, { ...look, large });
      const words = spoken();
      first.unmount();
      const { unmount } = await open(id, change, { ...look, large });
      expect(spoken()).toBe(words);
      unmount();
    }
  });
});

describe('the bands', () => {
  const total = () => /合計([\d.]+) ?kW/.exec(text())?.[1] ?? null;
  const outlines = (side: string) =>
    [...card().querySelectorAll(`[data-side="${side}"] [data-place]`)].map(
      (path) => path.getAttribute('d') !== '',
    );

  it('are there for what flows, and move', async () => {
    const { rerender } = await open('merged', {
      ...{ pv_power_w: 240, grid_power_w: -30, battery_power_w: -430, house_power_w: 700 },
    });
    expect([outlines('above'), outlines('below')]).toEqual([
      [true, true, true],
      [false, true, false],
    ]);
    expect(total()).toBe('0.70');
    expect(card().querySelectorAll('[data-moving]')).toHaveLength(2);
    // What is covered is all that is around them.
    const around = card().querySelector('[data-side="above"] svg:last-child path');
    expect(around?.getAttribute('d')?.match(/M/g)).toHaveLength(4);
    rerender(show({ pv_power_w: 0, grid_power_w: 0, battery_power_w: 0, house_power_w: 0 }, {}));
    expect(card().querySelectorAll('[data-moving]')).toHaveLength(0);
    expect(total()).toBe('0.00');
  });

  it('stand still and are pale if the values are old', async () => {
    await open('merged', {}, { isStale: true });
    expect(card().querySelectorAll('[data-moving]')).toHaveLength(0);
    expect(card().querySelectorAll('[data-stale]')).toHaveLength(2);
    expect(outlines('above')).toContain(true);
  });

  it('have no total if that would be wrong', async () => {
    const sum = { pv_power_w: 1000, grid_power_w: 0, battery_power_w: 0, house_power_w: 1000 };
    const { rerender } = await open('merged', sum);
    expect(total()).toBe('1.00');
    rerender(show({ ...sum, house_power_w: 1200 }));
    expect(total()).toBeNull();
    rerender(show({ ...sum, grid_power_w: null }));
    expect(total()).toBeNull();
  });
});
