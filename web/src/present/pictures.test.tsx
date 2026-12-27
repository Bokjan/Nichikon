import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Reading, Weather } from '../api/client';
import { reading } from '../test/eventSource';
import { weatherOf } from '../test/server';
import { FlowCard } from './FlowCard';
import type { Highest } from './highest';
import { type Large, PICTURES, pictureOf } from './pictures';
import { choosePicture } from './usePicture';

/** In Japan. */
const NOON = Date.parse('2026-12-24T03:00:00Z');
const KEY = 'nichikon.picture';
const HIGHEST: Highest = { day: '2026-12-24', solar: 4380, house: 3020 };
const LARGE: Large = {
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
interface Look {
  isStale?: boolean;
  isIslanded?: boolean;
  large?: boolean;
  minute?: number;
  weather?: Weather | null;
}
function show(change: Shown = {}, look: Look = {}) {
  const { isStale = false, isIslanded = false, large = false, minute = NOON } = look;
  const { weather = null } = look;
  return (
    <FlowCard
      reading={change && reading(change)}
      isStale={isStale}
      isIslanded={isIslanded}
      minute={minute}
      timeZone="Asia/Tokyo"
      highest={HIGHEST}
      weather={weather}
      {...(large && { large: LARGE })}
    />
  );
}

/** Opens the card with a picture that was chosen before, and waits for its code. */
async function open(id: string, ...given: Parameters<typeof show>) {
  localStorage.setItem(KEY, id);
  const result = render(show(...given));
  await arrive(id);
  return result;
}

/** Waits for the code of a picture. */
async function arrive(id: string) {
  const { code } = pictureOf(id);
  await act(() => vi.waitFor(() => expect(code.read().Show).not.toBeNull()));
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
    for (const { id } of PICTURES) await arrive(id);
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

  it('has a name on its button for those who see it as well', async () => {
    render(show());
    expect(button().querySelector('[class*=_tip_]')?.textContent).toBe('図を切り替える');
  });

  it('says which one is shown, and what each of them is', async () => {
    await open('merged');
    fireEvent.click(button());
    const dialog = within(screen.getByRole('dialog', { name: '図の切り替え' }));
    const choices = dialog.getAllByRole('button').slice(0, -1);
    expect(choices.map((choice) => choice.getAttribute('aria-pressed'))).toEqual([
      'false',
      'true',
      'false',
    ]);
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

describe('where another picture has to take its place', () => {
  /** What a style sheet would say, which can change. */
  function media(...matching: string[]) {
    const now = new Set(matching);
    const listeners = new Set<() => void>();
    vi.stubGlobal('matchMedia', (query: string) => ({
      get matches() {
        return now.has(query);
      },
      addEventListener: (_: string, tell: () => void) => listeners.add(tell),
      removeEventListener: (_: string, tell: () => void) => listeners.delete(tell),
    }));
    return (query: string, isOn: boolean) => {
      if (isOn) now.add(query);
      else now.delete(query);
      act(() => {
        for (const tell of listeners) tell();
      });
    };
  }
  const isStandard = () => card().querySelector('[class*=_flow_]') !== null;

  it('is the first one on paper, whatever is chosen', async () => {
    for (const { id } of PICTURES) {
      const change = media();
      const { unmount } = await open(id);
      expect(isStandard()).toBe(id === 'standard');
      change('print', true);
      expect([isStandard(), card().dataset.behind]).toEqual([true, undefined]);
      change('print', false);
      expect(isStandard()).toBe(id === 'standard');
      // This comes first, before the pages are counted.
      act(() => void window.dispatchEvent(new Event('beforeprint')));
      expect(isStandard()).toBe(true);
      act(() => void window.dispatchEvent(new Event('afterprint')));
      expect(isStandard()).toBe(id === 'standard');
      unmount();
    }
  });

  it('is the first one instead of the scenery where the system chooses the colours', async () => {
    media('(forced-colors: active)');
    const { unmount } = await open('scene');
    expect([isStandard(), card().dataset.behind]).toEqual([true, undefined]);
    fireEvent.click(button());
    const ticked = within(screen.getByRole('dialog')).getByRole('button', { pressed: true });
    expect(ticked.textContent).toMatch(
      /^風景.*この端末のコントラストの設定に合わせて、「標準」を表示しています。$/,
    );
    unmount();
    await open('merged');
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
      // The first one has it there, and the others what comes from it.
      const words = id === PICTURES[0].id ? spoken() : spoken().replace('太陽光', '発電');
      expect(words).toContain(id === PICTURES[0].id ? '太陽光' : '発電 ');
      first.unmount();
      const { unmount } = await open(id, change, { ...look, large });
      expect(spoken()).toBe(words);
      unmount();
    }
  });
});

describe('the light on the charge of the battery', () => {
  const lights = () =>
    [...card().querySelectorAll<HTMLElement>('[data-change]')].map((one) => one.dataset.change);
  /** The scenery has it in the cabinet as well, and on a phone the bar is in a card of its own. */
  const PLACES = { standard: 1, merged: 1, scene: 2 };

  it.each(Object.entries(PLACES))('goes where the power goes in %s', async (id, count) => {
    const { rerender } = await open(id, { battery_power_w: 430 }, { large: true });
    expect(lights()).toEqual(Array(count).fill('from_house'));
    rerender(show({ battery_power_w: -430 }, { large: true }));
    expect(lights()).toEqual(Array(count).fill('to_house'));
  });

  it.each(Object.keys(PLACES))('is not there if nothing is known to flow in %s', async (id) => {
    const { rerender } = await open(id, { battery_power_w: 0 }, { large: true });
    expect(lights()).toEqual([]);
    for (const [change, look] of [
      [{ battery_power_w: null }, {}],
      [{ battery_power_w: 430, soc_percent: null }, {}],
      [{ battery_power_w: 430 }, { isStale: true }],
    ] as const) {
      rerender(show(change, { large: true, ...look }));
      expect(lights()).toEqual([]);
    }
  });

  const waves = () => [
    ...card().querySelectorAll<HTMLElement | SVGElement>('[data-change] > [class*=_wave_]'),
  ];

  const edges = (rect: Element | null | undefined) => {
    const y = Number(rect?.getAttribute('y'));
    return { top: y, bottom: y + Number(rect?.getAttribute('height')) };
  };

  it.each(Object.entries(PLACES))('is never without a wave in %s', async (id, count) => {
    for (const soc_percent of [1, 34, 100]) {
      const { unmount } = await open(id, { battery_power_w: 430, soc_percent }, { large: true });
      expect(waves()).toHaveLength(count * 2);
      unmount();
    }
  });

  it.each(Object.keys(PLACES))('goes on when values change in %s', async (id) => {
    const { rerender } = await open(id, { battery_power_w: 430, soc_percent: 34 }, { large: true });
    const before = waves();
    rerender(show({ battery_power_w: -430, soc_percent: 33 }, { large: true }));
    // Other elements would begin again.
    const after = waves();
    expect(after).toHaveLength(before.length);
    after.forEach((wave, index) => {
      expect(wave).toBe(before[index]);
    });
  });

  it.each([1, 34, 100])('stays on the filled part of the ring at %d%%', async (soc_percent) => {
    await open('standard', { battery_power_w: 430, soc_percent }, { large: true });
    for (const wave of waves()) {
      const length = Number.parseFloat(wave.getAttribute('stroke-dasharray') ?? '');
      const way = Number.parseFloat(wave.style.getPropertyValue('--way').replace('rotate(', ''));
      expect(length).toBeGreaterThan(0);
      expect(length + way / 3.6).toBeCloseTo(soc_percent);
    }
  });

  it.each([1, 34, 100])('stays on the filled part of the bar at %d%%', async (soc_percent) => {
    await open('merged', { battery_power_w: 430, soc_percent }, { large: true });
    expect(waves()).not.toHaveLength(0);
    for (const wave of waves()) {
      expect(Number.parseFloat(wave.parentElement?.style.width ?? '')).toBeCloseTo(soc_percent);
      // In percent of the filled part, and how far it goes in percent of its own length.
      const length = Number.parseFloat(wave.style.width);
      const way = Number.parseFloat(
        wave.style.getPropertyValue('--way').replace('translateX(', ''),
      );
      expect(length).toBeGreaterThan(0);
      expect(length * (1 + way / 100)).toBeCloseTo(100);
    }
  });

  it('stays on the filled part of the cabinet', async () => {
    // On a phone, the bar is not in this card. The filled part and its light become higher together.
    await open('scene', { battery_power_w: 430, soc_percent: 34 });
    expect(waves()).not.toHaveLength(0);
    for (const wave of waves()) {
      const filled = wave.closest('[class*=_level_]')?.querySelector('rect');
      const { top, bottom } = edges(filled);
      const light = edges(wave);
      const way = Number.parseFloat(
        wave.style.getPropertyValue('--way').replace('translateY(', ''),
      );
      expect(light.bottom).toBeCloseTo(bottom);
      expect(light.top).toBeGreaterThan(top);
      expect(light.top + way).toBeCloseTo(top);
    }
  });
});

describe('the scenery', () => {
  const NIGHT = Date.parse('2026-12-24T14:00:00Z');
  const one = (name: string) => card().querySelector(`[class*=_${name}_]`) as SVGElement;
  /** Both are in a group that comes and goes. */
  const isUp = (name: 'sun' | 'moon') =>
    one(name)?.closest('[opacity]')?.getAttribute('opacity') === '1';
  const line = (of: string) => card().querySelector(`[data-of="${of}"]`) as SVGElement;
  const brightness = (name: string) => Number(one(name).style.getPropertyValue('--bright'));
  const place = () => ['cx', 'cy'].map((key) => one('sun').getAttribute(key)).join(' ');

  it('is chosen from the list, and goes to the edges of the card', async () => {
    await open('standard');
    expect(card().dataset.behind).toBeUndefined();
    fireEvent.click(button());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: /^風景/ }));
    await arrive('scene');
    expect(card().dataset.behind).toBe('true');
    expect(one('scenery')).not.toBeNull();
    expect(localStorage.getItem(KEY)).toBe('scene');
  });

  it('has the sun by day and the moon and the stars at night', async () => {
    const { rerender } = await open('scene');
    expect([isUp('sun'), isUp('moon'), one('stars')]).toEqual([true, false, null]);
    expect(brightness('light')).toBeGreaterThan(0);
    // A little power that comes when the sun is not up is in the panels, but no light falls from the sky.
    rerender(show({ pv_power_w: 40 }, { minute: NIGHT }));
    expect([isUp('sun'), isUp('moon')]).toEqual([false, true]);
    expect(one('stars')).not.toBeNull();
    expect(brightness('light')).toBe(0);
    expect(brightness('reflection')).toBeGreaterThan(0);
  });

  it('has the lit side of the moon on the right while it waxes, and on the left while it wanes', async () => {
    /** On which side of the middle the edge of the lit part goes down, and the border of the shade up again. */
    const sides = () => {
      const path = one('moon').getAttribute('d') ?? '';
      const [edge, shade] = [...path.matchAll(/a\S+ \S+ 0 0 ([01])/g)].map(([, sweep]) => sweep);
      return [edge === '1' ? 'right' : 'left', shade === '0' ? 'right' : 'left'];
    };
    const night = (time: string) => show({}, { minute: Date.parse(`${time}:00+09:00`) });
    // A crescent has both on one side, and what is more than half has them on two.
    const { rerender } = await open(
      'scene',
      {},
      { minute: Date.parse('2026-12-13T18:00:00+09:00') },
    );
    expect(sides()).toEqual(['right', 'right']);
    rerender(night('2026-12-21T19:00'));
    expect(sides()).toEqual(['right', 'left']);
    rerender(night('2026-12-28T23:30'));
    expect(sides()).toEqual(['left', 'right']);
    rerender(night('2026-12-06T05:00'));
    expect(sides()).toEqual(['left', 'left']);
  });

  it('has a round moon, wherever it is', async () => {
    const { rerender } = await open('scene', {}, { minute: NIGHT });
    for (let minute = 0; minute < 60; minute++) {
      rerender(show({}, { minute: NIGHT + minute * 60_000 }));
      const numbers =
        one('moon')
          .getAttribute('d')
          ?.match(/-?[\d.]+/g)
          ?.map(Number) ?? [];
      const [x, top, radius = 0, high, , , , across, down = 0, , , , , , , up] = numbers;
      // Half a circle needs ends that are two radii apart. It is the same circle as that of the shade.
      expect([high, across, down, up]).toEqual([radius, 0, 2 * radius, -2 * radius]);
      const disc = one('moon').previousElementSibling as Element;
      const [cx, cy, r] = ['cx', 'cy', 'r'].map((key) => Number(disc.getAttribute(key)));
      expect([x, r]).toEqual([cx, radius]);
      expect(top).toBeCloseTo((cy ?? 0) - radius, 3);
    }
  });

  it('fades the moon while it goes', async () => {
    const { rerender } = await open('scene', {}, { minute: NIGHT });
    const opacities: number[] = [];
    // It sets shortly after midnight.
    for (let minute = 0; minute < 50; minute++) {
      const time = Date.parse('2026-12-17T23:25:00+09:00') + minute * 60_000;
      rerender(show({}, { minute: time }));
      opacities.push(Number(one('moon')?.closest('[opacity]')?.getAttribute('opacity') ?? 0));
    }
    expect([opacities[0], opacities.at(-1)]).toEqual([1, 0]);
    expect(opacities.filter((opacity) => opacity > 0.1 && opacity < 0.9).length).toBeGreaterThan(
      10,
    );
  });

  it('has only stars in a night without a moon, and none of them near a moon', async () => {
    const stars = () =>
      [...one('stars').innerHTML.matchAll(/M(\S+) (\S+)h0/g)].map(([, x, y]) => [
        Number(x),
        Number(y),
      ]);
    const { rerender } = await open(
      'scene',
      {},
      { minute: Date.parse('2026-12-09T21:00:00+09:00') },
    );
    expect(one('moon')).toBeNull();
    const all = stars().length;
    expect(all).toBeGreaterThan(10);
    // The night of a full moon, which is up in all of it.
    const counts = Array.from({ length: 40 }, (_, index) => {
      rerender(show({}, { minute: Date.parse('2026-12-24T19:00:00+09:00') + index * 900_000 }));
      const disc = one('moon').previousElementSibling as Element;
      const [x, y, r] = ['cx', 'cy', 'r'].map((key) => Number(disc.getAttribute(key)));
      for (const [left = 0, top = 0] of stars()) {
        expect(Math.hypot(left - (x ?? 0), top - (y ?? 0))).toBeGreaterThan(2 * (r ?? 0));
      }
      return stars().length;
    });
    expect(Math.max(...counts)).toBeLessThanOrEqual(all);
    expect(Math.min(...counts)).toBeLessThan(all);
  });

  it('shines as much as there is power', async () => {
    const { rerender } = await open('scene', { pv_power_w: 5000 });
    const much = [brightness('light'), brightness('reflection')];
    rerender(show({ pv_power_w: 300 }));
    const little = [brightness('light'), brightness('reflection')];
    for (const [index, value] of little.entries()) {
      expect(value).toBeGreaterThan(0);
      expect(value).toBeLessThan(much[index] ?? 0);
    }
    for (const pv_power_w of [0, 4, null]) {
      rerender(show({ pv_power_w }));
      expect([brightness('light'), brightness('reflection')]).toEqual([0, 0]);
    }
  });

  it('has no hour if the values are old, and nothing moves or shines', async () => {
    await open('scene', {}, { isStale: true, isIslanded: true });
    expect([one('sun'), one('moon'), one('stars')]).toEqual([null, null, null]);
    expect(one('scenery').getAttribute('style')).toContain('--top: var(--old-top)');
    expect([brightness('light'), brightness('reflection')]).toEqual([0, 0]);
    expect(one('moving')).toBeNull();
    expect(one('whole').dataset.stale).toBe('true');
    // Whether the grid is still away is not known.
    expect(text()).not.toContain('自立運転中');
  });

  it('changes with the minute, and keeps all that is there', async () => {
    const { rerender } = await open('scene');
    const before = [...card().querySelectorAll('*')];
    const [at, moving] = [place(), one('moving').getAttribute('style')];
    rerender(show({}, { minute: NOON + 60_000 * 20 }));
    expect(place()).not.toBe(at);
    expect([...card().querySelectorAll('*')]).toEqual(before);
    expect(one('moving').getAttribute('style')).toBe(moving);
  });

  it('makes nothing anew for the values of each second, so that no movement begins again', async () => {
    const { rerender } = await open('scene', { pv_power_w: 4200, house_power_w: 850 });
    const before = [...card().querySelectorAll('*')];
    const [paths, moving] = [
      [...line('battery').querySelectorAll('path')].map((path) => path.getAttribute('d')),
      one('moving').getAttribute('style'),
    ];
    rerender(
      show({ pv_power_w: 900, house_power_w: 5000, grid_power_w: -2000, battery_power_w: 90 }),
    );
    const after = [...card().querySelectorAll('*')];
    expect(after).toHaveLength(before.length);
    expect(after.every((element, index) => element === before[index])).toBe(true);
    expect(
      [...line('battery').querySelectorAll('path')].map((path) => path.getAttribute('d')),
    ).toEqual(paths);
    expect(one('moving').getAttribute('style')).toBe(moving);
  });

  it('has a line for what is known, and arrows on it that point where something flows', async () => {
    const arrows = (of: string) => line(of).querySelectorAll('[class*=_moving_]').length;
    const { rerender } = await open('scene', { grid_power_w: -500, battery_power_w: 0 });
    expect([arrows('grid') > 0, arrows('battery')]).toEqual([true, 0]);
    expect(line('grid').dataset).toMatchObject({ color: 'grid' });
    expect(line('battery').dataset.idle).toBe('true');
    const way = () => one('moving').style.getPropertyValue('--way');
    const sense = () => one('moving').style.getPropertyValue('--sense');
    expect(way()).not.toContain('-');
    expect(sense()).toBe('1');
    rerender(show({ grid_power_w: 500, battery_power_w: null, house_power_w: null }));
    expect(line('grid').dataset).toMatchObject({ color: 'sold' });
    expect(way()).toContain('-');
    expect(sense()).toBe('-1');
    expect(line('battery').dataset.unknown).toBe('true');
    expect(line('used')).toBeNull();
  });

  it('does not show a battery as empty whose charge is not known', async () => {
    const { rerender } = await open('scene', { soc_percent: 0 });
    const isHatched = () => card().querySelector('[class*=_unknown_]') !== null;
    expect([one('level').style.transform, isHatched()]).toEqual(['scaleY(0)', false]);
    rerender(show({ soc_percent: null }));
    expect([one('level'), isHatched()]).toEqual([null, true]);
  });

  it('says that there is no grid, and shows its line as cut off', async () => {
    await open('scene', { grid_power_w: 0 }, { isIslanded: true });
    expect(text()).toContain('自立運転中');
    expect(line('grid').dataset.off).toBe('true');
    expect(one('pole').dataset.off).toBe('true');
  });

  it('has names of its own for its colours, so that two of them can be on a page', async () => {
    localStorage.setItem(KEY, 'scene');
    render(
      <>
        {show()}
        {show()}
      </>,
    );
    await arrive('scene');
    const ids = [...document.querySelectorAll('[class*=_scenery_] [id]')].map(({ id }) => id);
    expect(ids.length).toBeGreaterThan(10);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe('the weather in the scenery', () => {
  const FORECAST = weatherOf({
    ...{ source: 'forecast', cloud_cover_percent: 60, precipitation: 'none' },
    position: { latitude: 35, longitude: 140 },
  });
  const NIGHT = Date.parse('2026-12-24T14:00:00Z');
  const count = (selector: string) => card().querySelectorAll(selector).length;
  const falls = (what: string) => count(`[data-what="${what}"] [data-layer]`);
  /** Everything that there is only because of the weather. */
  const seen = () => ({
    clouds: count('[class*=_cloud_]:not([data-grey])'),
    ceiling: count('[class*=_cloud_][data-grey]'),
    rain: falls('rain'),
    snow: falls('snow'),
  });
  const NOTHING = { clouds: 0, ceiling: 0, rain: 0, snow: 0 };
  const credit = () => screen.queryByRole<HTMLAnchorElement>('link');
  const known = (change: Partial<Weather>) => ({ weather: { ...FORECAST, ...change } });

  it('is not there if nothing is known, with or without an answer', async () => {
    const { rerender } = await open('scene');
    const before = card().innerHTML;
    expect(seen()).toEqual(NOTHING);
    rerender(show({}, { weather: weatherOf() }));
    expect(card().innerHTML).toBe(before);
    expect(credit()).toBeNull();
  });

  it('differs for each kind of weather and strength', async () => {
    // Each opened anew, or those that are still going would count as well.
    let last = 0;
    for (const cloud_cover_percent of [0, 20, 60]) {
      const { unmount } = await open('scene', {}, known({ cloud_cover_percent }));
      const { clouds, ...others } = seen();
      if (cloud_cover_percent === 0) expect(clouds).toBe(0);
      else expect(clouds).toBeGreaterThan(last);
      expect(others).toEqual({ ceiling: 0, rain: 0, snow: 0 });
      last = clouds;
      unmount();
    }
    const { rerender: change } = await open('scene', {}, known({ cloud_cover_percent: 95 }));
    expect(seen()).toEqual({ ...NOTHING, ceiling: 4 });
    for (const what of ['rain', 'snow'] as const) {
      const layers = (['light', 'moderate', 'heavy'] as const).map((intensity) => {
        change(show({}, known({ precipitation: what, intensity })));
        return falls(what);
      });
      expect(layers).toEqual([1, 2, 3]);
    }
  });

  it('goes slowly, and is not there any more after that', async () => {
    const { rerender } = await open('scene', {}, known({ precipitation: 'rain' }));
    vi.useFakeTimers();
    rerender(show());
    expect(falls('rain')).toBe(1);
    expect(count('[data-gone]')).toBeGreaterThan(0);
    expect(credit()).not.toBeNull();
    act(() => vi.advanceTimersByTime(5000));
    expect(seen()).toEqual(NOTHING);
    expect(credit()).toBeNull();
  });

  it('comes slowly, but is there at once if it was known before', async () => {
    const first = () => count('[data-first]');
    const parts = () => count('[class*=_fading_]');
    const { rerender, unmount } = await open('scene');
    rerender(show({}, known({ precipitation: 'snow' })));
    expect(parts()).toBeGreaterThan(4);
    expect(first()).toBe(0);
    unmount();
    const { rerender: change } = await open('scene', {}, known({ precipitation: 'snow' }));
    expect(parts()).toBeGreaterThan(4);
    expect(first()).toBe(parts());
    // What goes and comes again does so slowly.
    vi.useFakeTimers();
    change(show());
    act(() => vi.advanceTimersByTime(5000));
    change(show({}, known({ precipitation: 'snow' })));
    expect(parts()).toBeGreaterThan(4);
    expect(first()).toBe(0);
  });

  it('is gone at once with old values', async () => {
    const { rerender } = await open('scene', {}, known({ precipitation: 'snow' }));
    expect(seen()).toMatchObject({ ceiling: 4, snow: 1 });
    rerender(show({}, { ...known({ precipitation: 'snow' }), isStale: true }));
    expect(seen()).toEqual(NOTHING);
    expect(credit()).toBeNull();
  });

  it('has names of its own in each picture, if there are several', async () => {
    const { rerender } = render(<div />);
    localStorage.setItem(KEY, 'scene');
    for (const cloud_cover_percent of [60, 95]) {
      rerender(
        <>
          {show({}, known({ cloud_cover_percent }))}
          {show({}, known({ cloud_cover_percent }))}
        </>,
      );
      await arrive('scene');
      const ids = [...document.querySelectorAll('[class*=_cloud_] [id]')].map(({ id }) => id);
      expect(ids.length).toBeGreaterThan(20);
      expect(new Set(ids).size).toBe(ids.length);
    }
  });

  it('has the light of the clouds from where the sun is, without beginning their movement again', async () => {
    const weather = known({ cloud_cover_percent: 60 });
    const clouds = () => [...card().querySelectorAll<SVGElement>('[class*=_cloud_]')];
    const light = () => clouds().map((cloud) => cloud.querySelector('radialGradient')?.outerHTML);
    const { rerender } = await open('scene', {}, weather);
    const [before, noon] = [clouds(), light()];
    const styles = before.map((cloud) => cloud.getAttribute('style'));
    rerender(show({}, { ...weather, minute: NOON + 3 * 3_600_000 }));
    expect(light()).not.toEqual(noon);
    expect(clouds()).toHaveLength(before.length);
    clouds().forEach((cloud, index) => {
      expect(cloud).toBe(before[index]);
      expect(cloud.getAttribute('style')).toBe(styles[index]);
    });
  });

  it('keeps the light of the clouds in place at midnight, and moves it slowly at dusk and dawn', async () => {
    const weather = known({ cloud_cover_percent: 60 });
    const lights = () =>
      [...card().querySelectorAll('[class*=_cloud_] radialGradient')].map((light) =>
        Number(light.getAttribute('cx')),
      );
    // Every minute from before sunset to after sunrise.
    const start = NIGHT - 7 * 3_600_000;
    const { rerender } = await open('scene', {}, { ...weather, minute: start });
    let before = lights();
    expect(before.length).toBeGreaterThan(0);
    for (let minute = start; minute < start + 16 * 3_600_000; minute += 60_000) {
      rerender(show({}, { ...weather, minute }));
      lights().forEach((light, index) => {
        expect(Math.abs(light - (before[index] ?? 0))).toBeLessThan(0.01);
      });
      before = lights();
    }
  });

  it('never says how bright it is: that is what the power does', async () => {
    const bright = () =>
      ['light', 'reflection'].map((name) =>
        card().querySelector<SVGElement>(`[class*=_${name}_]`)?.style.getPropertyValue('--bright'),
      );
    const { rerender } = await open('scene', { pv_power_w: 5000 });
    const clear = bright();
    rerender(show({ pv_power_w: 5000 }, known({ cloud_cover_percent: 100 })));
    expect(bright()).toEqual(clear);
  });

  it('lets the sun through the clouds if much is generated, and only by day', async () => {
    const through = () =>
      Number(
        card().querySelector<SVGElement>('[class*=_glow_]')?.style.getPropertyValue('--through'),
      );
    const grey = known({ cloud_cover_percent: 100 });
    const { rerender } = await open('scene', { pv_power_w: 5000 }, grey);
    expect(through()).toBeGreaterThan(0.8);
    rerender(show({ pv_power_w: 200 }, grey));
    expect(through()).toBe(0);
    rerender(show({ pv_power_w: 5000 }, { ...grey, minute: NIGHT }));
    expect(through()).toBe(0);
  });

  it('lets hardly any ray through a closed ceiling with a few hundred watts', async () => {
    const rays = () =>
      Number(
        card().querySelector<SVGElement>('[class*=_through_]')?.style.getPropertyValue('--through'),
      );
    const { rerender } = await open('scene', { pv_power_w: 300 });
    expect(rays()).toBe(1);
    rerender(show({ pv_power_w: 300 }, known({ cloud_cover_percent: 70 })));
    expect(rays()).toBe(1);
    for (const change of [
      { cloud_cover_percent: 100 },
      { precipitation: 'rain' as const },
      { precipitation: 'snow' as const },
    ]) {
      rerender(show({ pv_power_w: 300 }, known(change)));
      expect(rays()).toBeLessThan(0.05);
      rerender(show({ pv_power_w: 5000 }, known(change)));
      expect(rays()).toBe(1);
    }
  });

  it('has the sun where it is at the home, also without weather', async () => {
    const place = () => card().querySelector('[class*=_sun_]')?.getAttribute('cx');
    const { rerender } = await open('scene');
    const usual = place();
    const at = (longitude: number) =>
      show({}, { weather: weatherOf({ position: { latitude: 35, longitude } }) });
    rerender(at(130));
    const west = place();
    rerender(at(145));
    // It comes up on the right, and in the east it is later in the day.
    expect(Number(west)).toBeGreaterThan(Number(usual));
    expect(Number(place())).toBeLessThan(Number(usual));
  });

  it('says who it is from only if it is from there and shown', async () => {
    const { rerender, unmount } = await open('scene', {}, { weather: FORECAST });
    const link = credit();
    expect(link?.textContent).toBe('天気：Open-Meteo');
    expect(link?.href).toBe('https://open-meteo.com/');
    expect(link?.target).toBe('_blank');
    expect(link?.rel.split(' ').sort()).toEqual(['noopener', 'noreferrer']);
    rerender(show({}, known({ cloud_cover_percent: 0 })));
    expect(credit()).not.toBeNull();
    unmount();
    for (const weather of [
      { ...FORECAST, source: 'generation' as const },
      { ...FORECAST, cloud_cover_percent: null, precipitation: null },
    ]) {
      const { unmount } = await open('scene', {}, { weather });
      expect(credit()).toBeNull();
      unmount();
    }
    await open('merged', {}, { weather: FORECAST });
    expect(credit()).toBeNull();
  });

  it('is over if the picture has a mistake, until it is chosen again', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const { rerender } = await open('scene', {}, { weather: FORECAST });
    expect(credit()).not.toBeNull();
    const isScene = () => card().querySelector('[class*=_scenery_]') !== null;
    // No time at all, for which there is no sky.
    rerender(show({}, { weather: FORECAST, minute: Number.NaN }));
    expect(isScene()).toBe(false);
    expect(text()).toContain('3.21');
    expect(credit()).toBeNull();
    rerender(show({}, { weather: FORECAST }));
    expect(isScene()).toBe(false);
    act(() => choosePicture(pictureOf('scene')));
    expect(isScene()).toBe(true);
  });

  it('is nothing for a screen reader but that link', async () => {
    const { rerender } = await open('scene');
    const words = spoken();
    rerender(show({}, { weather: { ...FORECAST, source: 'generation' } }));
    expect(spoken()).toBe(words);
    rerender(show({}, known({ precipitation: 'rain' })));
    expect(spoken().replace('天気：Open-Meteo', '')).toBe(words);
  });

  it('makes nothing anew for the values of each second', async () => {
    const { rerender } = await open('scene', {}, known({ precipitation: 'rain' }));
    const before = [...card().querySelectorAll('*')];
    rerender(show({ pv_power_w: 90 }, known({ precipitation: 'rain' })));
    const after = [...card().querySelectorAll('*')];
    expect(after).toHaveLength(before.length);
    expect(after.every((element, index) => element === before[index])).toBe(true);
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

  it('are left out, and do not move, where one of them is not known', async () => {
    const some = { pv_power_w: 1000, grid_power_w: 0, battery_power_w: 0, house_power_w: 1000 };
    const moving = () =>
      [...card().querySelectorAll('[data-moving]')].map((one) => one.getAttribute('data-side'));
    const isEmpty = () => card().querySelector('[data-empty]') !== null;
    const { unmount } = await open('merged', { ...some, pv_power_w: null });
    expect([outlines('above'), moving(), isEmpty()]).toEqual([
      [false, false, false],
      ['below'],
      false,
    ]);
    unmount();
    await open('merged', { ...some, grid_power_w: null });
    expect([outlines('above'), outlines('below'), moving(), isEmpty()]).toEqual([
      ...[
        [false, false, false],
        [false, false, false],
      ],
      ...[[], true],
    ]);
    expect(text()).not.toContain('合計');
    // What is known is still there.
    expect(text()).toContain('発電1.00kW');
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
