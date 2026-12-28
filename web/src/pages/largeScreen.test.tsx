import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import type { ComponentProps } from 'react';
import { MemoryRouter, useLocation } from 'react-router';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { EnergyItem, LiveState, Reading } from '../api/client';
import { SessionStore } from '../session/store';
import { FakeEventSource, reading, STATE } from '../test/eventSource';
import { come } from '../test/near';
import { homeLink, setVisibility } from '../test/page';
import { FakeServer, failure, HOME, PARENTS } from '../test/server';

// jsdom has no canvas, and the curves are the same as on a phone.
vi.mock('../charts/LineChart', () => ({ default: () => null }));
const { bars } = vi.hoisted(() => ({ bars: { isBroken: false } }));
vi.mock('../charts/PlainBars', async (load) => {
  const { PlainBars } = await load<typeof import('../charts/PlainBars')>();
  return {
    PlainBars: (props: ComponentProps<typeof PlainBars>) => {
      if (bars.isBroken) throw new Error('no bars');
      return PlainBars(props);
    },
  };
});

/** Loading them takes real time, for which the tests do not wait. */
beforeAll(async () => {
  await Promise.all([
    ...[import('../charts/LineChart'), import('./HistoryPage')],
    ...[import('../present/Merged'), import('../present/scene/Scene')],
  ]);
});

const MINUTE = 60_000;
/** Half past one in Japan, on a Thursday. */
const NOW = Date.parse('2026-12-24T04:30:00Z');
const KNOWN: Partial<EnergyItem> = {
  ...{ pv_wh: 1000, house_wh: 2000, bought_wh: 500, sold_wh: 200 },
  ...{ charged_wh: 300, discharged_wh: 400, has_data: true },
};
/** As the server says it of an item in which nothing is missing: `gap_from` is only there after a gap. */
const complete = (unit: string): Partial<EnergyItem> => ({
  ...{ gap_from: null, samples: unit === 'hour' ? 60 : 1440 },
});

let server: FakeServer;
/** Of the window, in em of the text size that the user has chosen. */
let size: { width: number; height: number };
/** Of the whole screen. */
let device: { width: number; height: number };
const sizeChanges = new Set<() => void>();

/** What a style sheet would say. */
function matches(query: string): boolean {
  return query.split(' and ').every((part) => {
    const [, limit, kind, dimension, em] =
      /\((min|max)-(device-)?(width|height): ([\d.]+)em\)/.exec(part) ?? [];
    if (limit === undefined) return false;
    const value = (kind ? device : size)[dimension as 'width' | 'height'];
    return limit === 'min' ? value >= Number(em) : value <= Number(em);
  });
}
function resize(width: number, height: number) {
  size = { width, height };
  act(() => {
    for (const tell of [...sizeChanges]) tell();
  });
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW, shouldAdvanceTime: false });
  size = { width: 120, height: 67.5 };
  device = size;
  sizeChanges.clear();
  vi.stubGlobal('matchMedia', (query: string) => ({
    get matches() {
      return matches(query);
    },
    addEventListener: (_: string, tell: () => void) => void sizeChanges.add(tell),
    removeEventListener: (_: string, tell: () => void) => void sizeChanges.delete(tell),
  }));
  bars.isBroken = false;
  server = new FakeServer();
  server.user = 'alice';
  server.energy = KNOWN;
  server.items = (_, unit) => complete(unit);
});

/** Lets time pass. Answers arrive in several steps, each of which takes a moment. */
async function pass(ms: number) {
  await act(() => vi.advanceTimersByTimeAsync(ms));
  for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(1));
}

/** Its colon is an element of its own. */
const colon = () => document.querySelector('[class*=_colon_]');
const clock = () => colon()?.parentElement?.textContent;

let address: { pathname: string; search: string };
function Address() {
  address = useLocation();
  return null;
}

const send = (event: 'state' | 'reading' | 'ping', data?: unknown) =>
  act(() => FakeEventSource.last.send(event, data));
const sendReading = (change: Partial<Reading> = {}) =>
  send('reading', reading({ ts: new Date(Date.now() - 1000).toISOString(), ...change }));

async function open(path = '/sites/1', state: Partial<LiveState> = {}) {
  render(
    <MemoryRouter initialEntries={[path]}>
      <App store={new SessionStore()} />
      <Address />
    </MemoryRouter>,
  );
  await pass(0);
  send('state', { ...STATE, ...state });
  await pass(0);
}

/** The server says something, as it does every 15 seconds. */
async function passConnected(ms: number) {
  for (let left = ms; left > 0; left -= 9000) {
    send('ping');
    await pass(Math.min(left, 9000));
  }
}

const card = (name: string) => screen.queryByRole('region', { name });
/** Text of a card, without its line breaks. */
const text = (name: string) => card(name)?.textContent?.replace(/\s+/g, ' ') ?? '';
const facts = (name: string) =>
  within(card(name) as HTMLElement)
    .getAllByRole('term')
    .map((term) => `${term.textContent} ${term.nextElementSibling?.textContent}`);
const isDashboard = () => 'dashboard' in document.documentElement.dataset;
const CARDS = ['自給率', '最近の7日間', '今月', 'システム'];
/** Those of the energy, without the totals of today. */
const asked = () => server.periods.filter((one) => /^energy .* (day|hour)$/.test(one));

describe('what there is room for', () => {
  it('is one column on a phone, with everything but what is for a wall', async () => {
    size = { width: 24, height: 50 };
    await open();
    expect(isDashboard()).toBe(false);
    const main = within(screen.getByRole('main'));
    const names = main.getAllByRole('heading', { level: 2 }).map((one) => one.textContent);
    expect(names).toEqual(['電力の流れ', '蓄電池', '今日の合計', '今日の推移', ...CARDS]);
    expect(screen.queryByRole('button', { name: '全画面で表示' })).toBeNull();
    expect(clock()).toBeUndefined();
  });

  it('is the same in two columns on a small PC', async () => {
    size = { width: 80, height: 50 };
    await open();
    for (const name of ['蓄電池', ...CARDS]) expect(card(name)).not.toBeNull();
    expect(isDashboard()).toBe(false);
    expect(clock()).toBeUndefined();
  });

  it('is a dashboard on a large one, which counts the menu', async () => {
    size = { width: 99, height: 50 };
    await open();
    expect(isDashboard()).toBe(true);
    for (const name of CARDS) expect(card(name)).not.toBeNull();
    expect(clock()).toBe('13:30');
    resize(98, 50);
    expect(isDashboard()).toBe(false);
    resize(99, 49);
    expect(isDashboard()).toBe(false);
    resize(99, 50);
    expect(isDashboard()).toBe(true);
    resize(40, 50);
    expect(isDashboard()).toBe(false);
  });

  it('is one on a smaller one if the menu is collapsed, which counts as well', async () => {
    size = { width: 89.5, height: 50 };
    await open();
    expect(isDashboard()).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: 'メニューを畳む' }));
    await pass(0);
    expect(isDashboard()).toBe(true);
    resize(89.4, 50);
    expect(isDashboard()).toBe(false);
    resize(89.5, 49);
    expect(isDashboard()).toBe(false);
    resize(89.5, 50);
    expect(isDashboard()).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: 'メニューを広げる' }));
    await pass(0);
    expect(isDashboard()).toBe(false);
  });

  it('is only that of this screen: the sizes of the others stay', async () => {
    await open();
    expect(isDashboard()).toBe(true);
    fireEvent.click(screen.getAllByRole('link', { name: '履歴' })[0] as HTMLElement);
    await pass(0);
    expect(address.pathname).toBe('/sites/1/history');
    expect(isDashboard()).toBe(false);
  });

  it('stays as it is while it is printed, whatever the size of the paper', async () => {
    const print = (name: string) => act(() => void window.dispatchEvent(new Event(name)));
    await open();
    print('beforeprint');
    resize(45, 65);
    expect(document.documentElement.dataset.dashboard).toBe('');
    expect(clock()).toBe('13:30');
    resize(120, 67.5);
    print('afterprint');
    expect(isDashboard()).toBe(true);
    resize(45, 65);
    expect(isDashboard()).toBe(false);
    print('beforeprint');
    resize(120, 67.5);
    expect(isDashboard()).toBe(false);
    print('afterprint');
    expect(isDashboard()).toBe(true);
  });

  it('is less if there is a band above it', async () => {
    await open();
    expect(document.documentElement.dataset.dashboard).toBe('');
    send('state', { ...STATE, grid: 'islanded' });
    expect(document.documentElement.dataset.dashboard).toBe('low');
    send('state', STATE);
    expect(document.documentElement.dataset.dashboard).toBe('');
  });
});

describe('a phone', () => {
  const RECENT = 'energy 2026-12-01 2026-12-25 day';
  const LAST_YEAR = 'energy 2025-12-01 2026-01-01 day';
  const count = (wanted: string) => asked().filter((one) => one === wanted).length;

  beforeEach(() => {
    size = { width: 24, height: 50 };
  });

  it('asks for what is far below only while somebody is near it', async () => {
    await open();
    expect(new Set(asked())).toEqual(
      new Set([
        'energy 2026-12-24 2026-12-25 day',
        'energy 2026-12-24 2026-12-25 hour',
        'energy 2026-12-23 2026-12-24 hour',
      ]),
    );
    // Its place is already there, but not on paper.
    expect(facts('今月')).toEqual(['発電 －', '消費 －', '買電 －', '売電 －']);
    const coming = () => CARDS.filter((name) => card(name)?.matches('[data-coming]'));
    expect(coming()).toEqual(['自給率', '最近の7日間', '今月']);
    await passConnected(30 * MINUTE);
    expect([count(RECENT), count(LAST_YEAR)]).toEqual([0, 0]);
    come(true);
    await pass(0);
    expect([count(RECENT), count(LAST_YEAR)]).toEqual([1, 1]);
    expect(facts('今月')[0]).toBe('発電 24.0 kWh');
    expect(coming()).toEqual([]);
    await passConnected(12 * MINUTE);
    expect([count(RECENT), count(LAST_YEAR)]).toEqual([2, 1]);
    come(false);
    await passConnected(30 * MINUTE);
    expect([count(RECENT), count(LAST_YEAR)]).toEqual([2, 1]);
    // With the totals of today, it is not old for that.
    expect(text('今月')).not.toContain('時点');
    expect(facts('今月')[0]).toBe('発電 24.0 kWh');
    come(true);
    await pass(0);
    expect([count(RECENT), count(LAST_YEAR)]).toEqual([3, 1]);
  });

  it('asks for nothing while it is hidden, whatever is near', async () => {
    await open();
    come(true);
    await pass(0);
    const before = server.requests.length;
    act(() => setVisibility('hidden'));
    await pass(3 * 60 * MINUTE);
    expect(server.requests.length).toBe(before);
  });

  it('has all totals beside yesterday, and the share only in its own card', async () => {
    await open();
    expect(text('今日の合計')).toMatch(/充電0\.3 kWh.*前日比 ±0\.0.*放電0\.4 kWh.*前日比 ±0\.0/);
    expect(text('今日の合計')).not.toContain('自給率');
    expect(text('自給率')).toContain('今日 75%');
  });

  it('says the charge once, whatever the picture is, and the highest power in each', async () => {
    server.power = { pv_power_w: [0, 3500, 100], house_power_w: [800, 500, 400] };
    for (const picture of ['standard', 'merged', 'scene']) {
      localStorage.setItem('nichikon.picture', picture);
      await open('/sites/1', { estimate: { kind: 'full', minutes: 120 } });
      sendReading({ soc_percent: 56, pv_power_w: 200, house_power_w: 1200 });
      expect(text('蓄電池')).toMatch(/約2時間で満充電残量 56%/);
      expect(text('電力の流れ')).not.toContain('56');
      expect(text('電力の流れ')).toContain('今日の発電の最大 3.50 kW');
      expect(text('電力の流れ')).toContain('今日の消費の最大 1.20 kW');
      cleanup();
    }
  });

  it('has the ring and the light of the first picture', async () => {
    await open();
    sendReading({ pv_power_w: 1500, soc_percent: 56 });
    const flow = card('電力の流れ') as HTMLElement;
    expect(flow.querySelector('[style*="--strength"]')).not.toBeNull();
    const ring = flow.querySelector('[stroke-dasharray]')?.getAttribute('stroke-dasharray');
    expect(Number.parseFloat(ring ?? '')).toBeCloseTo(56);
  });

  it('keeps the values of now if one of the cards below fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    bars.isBroken = true;
    await open();
    sendReading();
    come(true);
    await pass(0);
    for (const name of CARDS) expect(card(name)).toBeNull();
    expect(text('電力の流れ')).toContain('太陽光 3.21 kW');
  });
});

describe('the dashboard', () => {
  it('gives way to what a phone has if one of its cards fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    bars.isBroken = true;
    await open();
    sendReading();
    expect(screen.getByRole('region', { name: '蓄電池' })).toBeDefined();
    expect(text('電力の流れ')).toContain('太陽光 3.21 kW');
    expect(card('最近の7日間')).toBeNull();
  });

  it('asks for each thing as often as it changes', async () => {
    await open();
    const recent = 'energy 2026-12-01 2026-12-25 day';
    const lastYear = 'energy 2025-12-01 2026-01-01 day';
    const [here, there] = [
      'energy 2026-12-24 2026-12-25 hour',
      'energy 2026-12-23 2026-12-24 hour',
    ];
    const count = () =>
      [recent, lastYear, here, there].map((one) => asked().filter((other) => other === one).length);
    expect(count()).toEqual([1, 1, 1, 1]);
    await passConnected(9 * MINUTE);
    expect(count()).toEqual([1, 1, 1, 1]);
    await passConnected(3 * MINUTE);
    expect(count()).toEqual([2, 1, 1, 1]);
    // Two minutes after the hour.
    await passConnected(18 * MINUTE);
    expect(count().slice(1)).toEqual([1, 1, 1]);
    await passConnected(4 * MINUTE);
    expect(count().slice(1)).toEqual([1, 2, 1]);
  });

  it('asks for nothing while nobody is looking or the server is away', async () => {
    await open();
    const before = server.requests.length;
    act(() => setVisibility('hidden'));
    await pass(3 * 60 * MINUTE);
    expect(server.requests.length).toBe(before);
    act(() => setVisibility('visible'));
    await pass(0);
    send('state', STATE);
    await pass(0);
    expect(server.requests.length).toBeGreaterThan(before);
  });

  it('goes over to the next day by itself', async () => {
    vi.setSystemTime(Date.parse('2026-12-31T14:59:30Z'));
    await open();
    expect(screen.getByText('12月31日（木）')).toBeDefined();
    await passConnected(MINUTE);
    expect(screen.getByText('1月1日（金）')).toBeDefined();
    expect(clock()).toBe('0:00');
    expect(asked()).toContain('energy 2026-12-26 2027-01-02 day');
    expect(asked()).toContain('energy 2026-01-01 2026-02-01 day');
    expect(text('今月')).toContain('1月1日');
  });

  it('has the time of the server, not that of this computer', async () => {
    server.now = () => Date.now() + 3 * 60 * MINUTE;
    await open();
    expect(clock()).toBe('16:30');
  });

  it('has everything of the battery in the flow', async () => {
    await open('/sites/1', { estimate: { kind: 'full', minutes: 120 } });
    sendReading({ soc_percent: 56 });
    expect(text('蓄電池')).toMatch(/残量 56%.*kWh.*約2時間で満充電/);
    const isUnknown = () =>
      card('電力の流れ')?.querySelector('[class*=_level_][data-unknown]') !== null;
    localStorage.setItem('nichikon.picture', 'merged');
    act(() => void window.dispatchEvent(new StorageEvent('storage')));
    await pass(0);
    expect(isUnknown()).toBe(false);
    sendReading({ soc_percent: null });
    expect(text('蓄電池')).toContain('残量 －');
    // As a bar, that is not the same as an empty one.
    expect(isUnknown()).toBe(true);
    sendReading({ battery_power_w: 0 });
    expect(text('蓄電池')).toContain('待機中');
  });

  it('has the highest power of today beside the sun and the house', async () => {
    server.power = { pv_power_w: [0, 3500, 100], house_power_w: [800, 500, 400] };
    await open();
    sendReading({ pv_power_w: 200, house_power_w: 1200 });
    expect(text('電力の流れ')).toContain('今日の発電の最大 3.50 kW');
    expect(text('電力の流れ')).toContain('今日の消費の最大 1.20 kW');
  });

  it('keeps the highest power when the menu or the window changes the layout', async () => {
    server.power = { pv_power_w: [0, 800], house_power_w: [400, 300] };
    await open();
    const most = () => /今日の発電の最大 ([\d.]+) kW/.exec(text('電力の流れ'))?.[1];
    // The curves do not have this minute yet.
    sendReading({ pv_power_w: 5000 });
    sendReading({ pv_power_w: 100 });
    expect(most()).toBe('5.00');
    for (const [width, height, isLarge] of [
      ...[[80, 50, false] as const, [120, 67.5, true] as const],
      ...[[24, 50, false] as const],
    ]) {
      resize(width, height);
      expect([isDashboard(), most()]).toEqual([isLarge, '5.00']);
    }
  });

  it('has the picture that was chosen in this browser, for every home and size', async () => {
    await open();
    const isMerged = () => card('電力の流れ')?.querySelector('[data-side]') !== null;
    expect(isMerged()).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: '図を切り替える' }));
    fireEvent.click(screen.getByRole('button', { name: /^合流/ }));
    await pass(0);
    expect(isMerged()).toBe(true);
    fireEvent.click(homeLink('実家'));
    await pass(0);
    expect(address.pathname).toBe('/sites/2');
    expect(isMerged()).toBe(true);
    resize(24, 50);
    await pass(0);
    expect(isDashboard()).toBe(false);
    expect(isMerged()).toBe(true);
  });

  it('says what time it is at the home, with a colon of its own to blink', async () => {
    await open();
    const first = colon();
    expect([first?.textContent, clock()]).toEqual([':', '13:30']);
    // The minute changes a second late.
    await pass(MINUTE + 1000);
    expect(clock()).toBe('13:31');
    // Another one would begin to blink anew.
    expect(colon()).toBe(first);
  });

  it('has the sky of the hour that it is at the home, by the clock of the server', async () => {
    localStorage.setItem('nichikon.picture', 'scene');
    const isNight = () => document.querySelector('[class*=_stars_]') !== null;
    for (const [width, height] of [
      [120, 67.5],
      [24, 50],
    ] as const) {
      size = { width, height };
      // By this browser, it is half past one in the afternoon.
      server.now = null;
      await open();
      expect(isNight()).toBe(false);
      cleanup();
      server.now = () => Date.now() + 8 * 60 * MINUTE;
      await open();
      expect(isNight()).toBe(true);
      cleanup();
    }
  });

  it('shines only as long as the sun does, and the value is of now', async () => {
    const glow = () => document.querySelector<HTMLElement>('[style*="--strength"]');
    const strength = () => Number(glow()?.style.getPropertyValue('--strength'));
    await open();
    sendReading({ pv_power_w: 1500 });
    expect(strength()).toBe(0.5);
    sendReading({ pv_power_w: 9000 });
    expect(strength()).toBe(1);
    sendReading({ pv_power_w: 0 });
    expect(glow()).toBeNull();
    sendReading({ pv_power_w: 9000 });
    await passConnected(4 * MINUTE);
    expect(glow()).toBeNull();
    // Neither has the ring of the battery its colour.
    expect(document.querySelectorAll('svg[data-stale]').length).toBe(2);
  });
});

describe('today beside yesterday', () => {
  it('is compared by the hours that are over', async () => {
    server.items = (start, unit) => ({
      ...complete(unit),
      ...(unit === 'hour' && start >= '2026-12-23T15' ? { pv_wh: 1100 } : {}),
    });
    await open();
    expect(text('今日の合計')).toContain('0時～13時を昨日と比較');
    expect(text('今日の合計')).toMatch(/発電1\.0 kWh昨日との差：.*前日比 \+1\.3/);
    expect(text('今日の合計')).toMatch(/充電0\.3 kWh.*前日比 ±0\.0/);
  });

  it('is left out on the first day', async () => {
    server.items = (start, unit) => {
      const first = unit === 'hour' ? '2026-12-24T01' : '2026-12-23T15';
      return start < first ? EMPTY : complete(unit);
    };
    server.extent = { first_day: '2026-12-24', last_day: '2026-12-24' };
    await open();
    expect(text('今日の合計')).not.toContain('昨日');
    expect(facts('自給率')).toEqual(['今月 75%']);
    expect(text('今月')).toContain('12月24日');
    expect(text('今月')).not.toContain('1日～');
  });

  it('is compared, without any note, if only some minutes are missing at the beginning', async () => {
    // The first hour of both days, and the first day of the month.
    const starts = ['2026-12-23T15', '2026-12-22T15', '2026-11-30T15'];
    server.items = (start, unit) => ({
      ...complete(unit),
      ...(starts.some((one) => start.startsWith(one)) && { samples: unit === 'hour' ? 40 : 900 }),
    });
    await open();
    expect(text('今日の合計')).toMatch(/充電0\.3 kWh.*前日比 ±0\.0/);
    for (const name of ['今日の合計', '自給率', '今月']) {
      expect(text(name)).not.toMatch(/※|＊|途中から/);
    }
  });

  it('says that it began in the course of yesterday or of the month', async () => {
    server.items = (start, unit) => {
      if (start < (unit === 'hour' ? '2026-12-23T02' : '2026-12-22T15')) return EMPTY;
      const isFirst = start.startsWith(unit === 'hour' ? '2026-12-23T02' : '2026-12-22T15');
      return { ...complete(unit), ...(isFirst && { samples: unit === 'hour' ? 30 : 750 }) };
    };
    server.extent = { first_day: '2026-12-23', last_day: '2026-12-24' };
    await open();
    expect(text('今日の合計')).toContain('昨日（0時～13時）は途中から測定を始めました。');
    expect(text('今月')).toContain('今月は途中から測定を始めました。');
    expect(text('今月')).toContain('12月23日～24日');
  });

  it('says why it is missing', async () => {
    server.items = (start, unit) => {
      const isGap = unit === 'hour' && start >= '2026-12-23T01' && start < '2026-12-23T06';
      const isAfter = unit === 'hour' && start.startsWith('2026-12-23T06');
      if (isGap) return EMPTY;
      return { ...complete(unit), ...(isAfter && { gap_from: '2026-12-23T01:00:00Z' }) };
    };
    await open();
    expect(text('今日の合計')).toContain('前日比 －※');
    expect(text('今日の合計')).toContain('昨日との差は表示できません');
    expect(text('今日の合計')).toMatch(/※昨日/);
  });
});

/** Nothing was measured. */
const EMPTY: Partial<EnergyItem> = {
  ...{ pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null },
  ...{ charged_wh: null, discharged_wh: null, has_data: false, samples: 0 },
};

describe('the new cards', () => {
  it('have the share of today and of other times', async () => {
    await open();
    expect(text('自給率')).toContain('今日 75%');
    expect(facts('自給率')).toEqual(['昨日 75%', '今月 75%', '去年の12月 75%']);
  });

  it('have shares that are nearly all or nearly nothing', async () => {
    server.items = (start, unit) => ({
      ...complete(unit),
      ...{ house_wh: 20_000, bought_wh: start < '2026-01-01' ? 19_900 : 80 },
    });
    await open();
    expect(facts('自給率')).toEqual(['昨日 99%以上', '今月 99%以上', '去年の12月 1%未満']);
  });

  it('leave out the year before if there was nothing', async () => {
    server.items = (start, unit) => (start < '2026-01-01' ? EMPTY : complete(unit));
    server.extent = { first_day: '2026-01-01', last_day: '2026-12-24' };
    await open();
    expect(facts('自給率')).toEqual(['昨日 75%', '今月 75%']);
  });

  it('do not take a missing value for 0', async () => {
    server.items = () => EMPTY;
    await open();
    expect(text('自給率')).toContain('今日 －');
    expect(text('最近の7日間')).toContain('最近の7日間の測定値はありません。');
    expect(facts('今月')).toEqual(['発電 －', '消費 －', '買電 －', '売電 －']);
  });

  it('add up the month, with today', async () => {
    await open();
    expect(facts('今月')).toEqual([
      '発電 24.0 kWh',
      '消費 48.0 kWh',
      '買電 12.0 kWh',
      '売電 4.8 kWh',
    ]);
    expect(text('今月')).toContain('12月1日～24日');
  });

  /** What does not have the look of something that is of now. */
  const pale = () =>
    ['自給率', '今月']
      .flatMap((name) => within(card(name) as HTMLElement).getAllByRole('term'))
      .filter((term) => term.closest('[data-stale]'))
      .map((term) => term.textContent);
  const isBarPale = () =>
    [...(card('最近の7日間') as HTMLElement).querySelectorAll('[data-pale]')].length === 1;

  it('are as old as the totals of today, although the days are fetched more seldom', async () => {
    await open();
    await passConnected(9 * MINUTE);
    expect([pale(), isBarPale()]).toEqual([[], false]);
    expect(text('今月')).not.toContain('時点');
    // The server is gone.
    await pass(5 * MINUTE);
    expect(text('今日の合計')).toContain('13:39時点');
    expect(text('今月')).toContain('13:39時点');
    expect(text('最近の7日間')).toContain('13:39時点');
    // The other times are over, and so are not old.
    expect(pale()).toEqual(['今月', '発電', '消費', '買電', '売電']);
    expect(isBarPale()).toBe(true);
  });

  it('are pale if the last reading is old, as the totals of today', async () => {
    await open();
    sendReading();
    expect([pale().length, isBarPale()]).toEqual([0, false]);
    send('state', { ...STATE, collector: { ...STATE.collector, connection: 'offline' } });
    expect([pale().length, isBarPale()]).toEqual([5, true]);
  });

  it('say so if they cannot be fetched, and try again', async () => {
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await open();
    await passConnected(MINUTE);
    expect(text('最近の7日間')).toContain('自動でもう一度試します');
    expect(text('今月')).toContain('今月の合計を取得できません。自動でもう一度試します。');
    server.overrides.clear();
    await passConnected(2 * MINUTE);
    expect(text('最近の7日間')).not.toContain('試します');
    expect(facts('今月')[0]).toBe('発電 24.0 kWh');
  });

  it('say how the system is', async () => {
    await open('/sites/1', { grid: 'islanded', health_percent: null });
    sendReading();
    expect(facts('システム')).toEqual([
      ...['コレクター 接続中', '蓄電システム 異常なし', '系統 自立運転中', '電池の健康度 －'],
    ]);
  });
});

describe('the last days', () => {
  const week = () => within(card('最近の7日間') as HTMLElement);

  it('lead to their history, today last', async () => {
    await open();
    const links = week().getAllByRole('link');
    expect(links.map(({ textContent }) => textContent)).toEqual([
      ...['18 金', '19 土', '20 日', '21 月', '22 火', '23 水', '今日'],
    ]);
    expect(links[0]?.getAttribute('href')).toBe('/sites/1/history/day/2026-12-18');
    expect(links[6]?.getAttribute('href')).toBe('/sites/1/history');
  });

  it('can be read and opened with the keyboard', async () => {
    await open();
    const surface = week().getByRole('slider', { name: '日ごとの値' });
    expect(surface.getAttribute('aria-valuetext')).toBe('今日（途中）、発電 1.0 kWh、消費 2.0 kWh');
    fireEvent.keyDown(surface, { key: 'ArrowLeft' });
    expect(surface.getAttribute('aria-valuetext')).toContain('12月23日（水）');
    fireEvent.keyDown(surface, { key: 'Enter' });
    expect(address.pathname).toBe('/sites/1/history/day/2026-12-23');
  });

  it('mark a day without values, and do not lead to one before the first record', async () => {
    server.items = (start, unit) => {
      if (unit !== 'day') return complete(unit);
      if (start < '2026-12-19T15' || start.startsWith('2026-12-21')) return EMPTY;
      const isAfter = start.startsWith('2026-12-22');
      return { ...complete(unit), ...(isAfter && { gap_from: '2026-12-21T15:00:00Z' }) };
    };
    server.extent = { first_day: '2026-12-20', last_day: '2026-12-24' };
    await open();
    expect(week().getAllByRole('link')).toHaveLength(5);
    const surface = week().getByRole('slider');
    fireEvent.keyDown(surface, { key: 'ArrowLeft' });
    fireEvent.keyDown(surface, { key: 'ArrowLeft' });
    expect(surface.getAttribute('aria-valuetext')).toBe('12月22日（火）、測定値がありません。');
    expect(document.querySelectorAll('[class*=_missing]')).toHaveLength(1);
  });
});

describe('the full view', () => {
  const button = (name: string) => screen.queryByRole('button', { name });
  const press = async (name: string) => {
    fireEvent.click(button(name) as HTMLElement);
    await pass(0);
  };
  /** The one at the side. That of a phone is always there, and only hidden with a style sheet. */
  const hasMenu = () => screen.queryAllByRole('navigation', { name: 'メニュー' }).length > 1;
  let element: Element | null;
  const locks: { release: ReturnType<typeof vi.fn> }[] = [];

  function setFullscreen(next: Element | null) {
    element = next;
    act(() => void document.dispatchEvent(new Event('fullscreenchange')));
  }

  beforeEach(() => {
    element = null;
    locks.length = 0;
    const define = (target: object, name: string, value: PropertyDescriptor) =>
      Object.defineProperty(target, name, { configurable: true, ...value });
    define(document, 'fullscreenElement', { get: () => element });
    define(document, 'fullscreenEnabled', { value: true, writable: true });
    define(document, 'exitFullscreen', { value: vi.fn(async () => setFullscreen(null)) });
    define(document.documentElement, 'requestFullscreen', {
      value: vi.fn(async () => setFullscreen(document.documentElement)),
    });
    define(navigator, 'wakeLock', {
      value: {
        request: vi.fn(async () => {
          const lock = { release: vi.fn(async () => {}) };
          locks.push(lock);
          return lock;
        }),
      },
    });
    return () => {
      for (const name of ['fullscreenElement', 'fullscreenEnabled', 'exitFullscreen'] as const) {
        Reflect.deleteProperty(document, name);
      }
      Reflect.deleteProperty(document.documentElement, 'requestFullscreen');
      Reflect.deleteProperty(navigator, 'wakeLock');
    };
  });

  it('takes away the menu, and keeps the display awake', async () => {
    await open();
    expect(hasMenu()).toBe(true);
    await press('全画面で表示');
    expect(address.search).toBe('?view=full');
    expect(hasMenu()).toBe(false);
    expect(element).toBe(document.documentElement);
    expect(locks).toHaveLength(1);
    expect(button('全画面で表示')).toBeNull();
    // It has taken the place of the one that was pressed, and says what it ends.
    expect(button('メニューを表示')).toBeNull();
    expect(document.activeElement).toBe(button('全画面表示を終了'));
    await press('全画面表示を終了');
    expect([address.search, hasMenu(), element]).toEqual(['', true, null]);
    expect(locks[0]?.release).toHaveBeenCalled();
    expect(document.activeElement).toBe(button('全画面で表示'));
  });

  // It is read from afar. What the attribute does is in tokens.css.
  it('lets the heading line grow, which is as large as usual only beside the menu', async () => {
    const isUsual = () =>
      screen.getByRole('heading', { level: 1 }).closest('[data-usual]') !== null;
    await open();
    expect(isUsual()).toBe(true);
    await press('全画面で表示');
    expect(isUsual()).toBe(false);
  });

  it('brings the menu back as it was, and is offered in the same windows', async () => {
    size = { width: 84, height: 50 };
    await open();
    fireEvent.click(button('メニューを畳む') as HTMLElement);
    await press('全画面で表示');
    expect([hasMenu(), isDashboard()]).toEqual([false, true]);
    expect(button('メニューを広げる')).toBeNull();
    setFullscreen(null);
    await pass(0);
    expect([hasMenu(), isDashboard()]).toEqual([true, false]);
    expect(button('メニューを広げる')).not.toBeNull();
    expect(button('全画面で表示')).not.toBeNull();
  });

  it('ends when the browser leaves it by itself', async () => {
    await open();
    await press('全画面で表示');
    setFullscreen(null);
    await pass(0);
    expect([address.search, hasMenu()]).toEqual(['', true]);
  });

  it('stays without the menu after a reload, and offers the rest of the screen again', async () => {
    await open('/sites/1?view=full');
    expect(hasMenu()).toBe(false);
    expect(element).toBeNull();
    expect(locks).toHaveLength(1);
    expect(button('メニューを表示')).not.toBeNull();
    expect(button('全画面表示を終了')).toBeNull();
    await press('全画面で表示');
    expect(element).not.toBeNull();
    expect(address.search).toBe('?view=full');
  });

  it('ends with Escape, unless that closes something else', async () => {
    await open('/sites/1?view=full');
    const surface = within(card('最近の7日間') as HTMLElement).getByRole('slider');
    fireEvent.keyDown(surface, { key: 'ArrowLeft' });
    fireEvent.keyDown(surface, { key: 'Escape' });
    await pass(0);
    expect(address.search).toBe('?view=full');
    fireEvent.click(button('住まいを切り替える') as HTMLElement);
    fireEvent.keyDown(screen.getByRole('button', { name: '閉じる' }), { key: 'Escape' });
    await pass(0);
    expect(address.search).toBe('?view=full');
    fireEvent.click(screen.getByRole('button', { name: '閉じる' }));
    fireEvent.keyDown(surface, { key: 'Escape' });
    await pass(0);
    expect(address.search).toBe('');
  });

  it('goes on with another home', async () => {
    await open();
    await press('全画面で表示');
    fireEvent.click(button('住まいを切り替える') as HTMLElement);
    const dialog = within(screen.getByRole('dialog', { name: '住まいの切り替え' }));
    fireEvent.click(dialog.getByRole('link', { name: new RegExp(PARENTS.name) }));
    await pass(0);
    expect(address).toMatchObject({ pathname: '/sites/2', search: '?view=full' });
    expect(hasMenu()).toBe(false);
    expect(element).not.toBeNull();
    expect(locks).toHaveLength(1);
  });

  it('ends on another screen', async () => {
    await open();
    await press('全画面で表示');
    const [day] = within(card('最近の7日間') as HTMLElement).getAllByRole('link');
    fireEvent.click(day as HTMLElement);
    await pass(0);
    expect(address.pathname).toBe('/sites/1/history/day/2026-12-18');
    expect([hasMenu(), element]).toEqual([true, null]);
    expect(locks[0]?.release).toHaveBeenCalled();
  });

  it('asks for the display again when somebody comes back', async () => {
    await open('/sites/1?view=full');
    act(() => setVisibility('hidden'));
    await pass(0);
    act(() => setVisibility('visible'));
    await pass(0);
    expect(locks).toHaveLength(2);
    expect(locks[1]?.release).not.toHaveBeenCalled();
  });

  it('works without anything of that in the browser', async () => {
    Reflect.deleteProperty(navigator, 'wakeLock');
    Reflect.deleteProperty(document.documentElement, 'requestFullscreen');
    Object.defineProperty(document, 'fullscreenEnabled', { configurable: true, value: undefined });
    await open();
    await press('全画面で表示');
    expect(hasMenu()).toBe(false);
    expect(button('全画面で表示')).toBeNull();
    await press('メニューを表示');
    expect(hasMenu()).toBe(true);
  });

  it('works if the browser refuses', async () => {
    const refuse = vi.fn(() => Promise.reject(new TypeError('no')));
    Object.defineProperty(navigator, 'wakeLock', {
      configurable: true,
      value: { request: refuse },
    });
    Object.defineProperty(document.documentElement, 'requestFullscreen', {
      ...{ configurable: true, value: refuse },
    });
    await open();
    await press('全画面で表示');
    expect(hasMenu()).toBe(false);
  });

  it('is only offered where there is room for the dashboard', async () => {
    size = { width: 90, height: 48 };
    device = { width: 90, height: 56 };
    await open();
    // Not in this window, but on all of the screen.
    expect(button('全画面で表示')).not.toBeNull();
    device = { width: 80, height: 50 };
    resize(80, 45);
    expect(button('全画面で表示')).toBeNull();
    resize(84, 50);
    expect(button('全画面で表示')).not.toBeNull();
  });

  it('does not take the menu away from a phone', async () => {
    size = { width: 24, height: 50 };
    await open('/sites/1?view=full');
    expect(screen.getAllByRole('navigation', { name: 'メニュー' }).length).toBeGreaterThan(0);
    expect(locks).toEqual([]);
    expect(button('メニューを表示')).toBeNull();
  });
});

it('has the name of the home, and only one of each heading', async () => {
  await open();
  sendReading();
  const heading = screen.getByRole('heading', { level: 1, name: HOME.name });
  // Where the end of a long one is cut off, this has all of it.
  expect(within(heading).getByTitle(HOME.name)).toBeDefined();
  const names = screen.getAllByRole('heading').map(({ textContent }) => textContent);
  expect(new Set(names).size).toBe(names.length);
});
