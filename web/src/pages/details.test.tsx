import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, useLocation, useNavigate } from 'react-router';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { EnergyItem } from '../api/client';
import type { HeatCanvasProps } from '../charts/HeatCanvas';
import type { Bars } from '../charts/option';
import { SessionStore } from '../session/store';
import { FakeServer, failure, later } from '../test/server';

// jsdom has no canvas. What a chart gets is all that is looked at here.
const { heats, bars } = vi.hoisted(() => ({
  heats: [] as HeatCanvasProps[],
  bars: [] as Bars[],
}));
vi.mock('../charts/HeatCanvas', async () => {
  const { memo } = await import('react');
  return {
    default: memo((props: HeatCanvasProps) => {
      heats.push(props);
      return null;
    }),
  };
});
vi.mock('../charts/BarChart', async () => {
  const { memo } = await import('react');
  return {
    default: memo((props: Bars) => {
      bars.push(props);
      return null;
    }),
  };
});
vi.mock('../charts/LineChart', () => ({ default: () => null }));

// Loading them takes real time, for which the tests do not wait.
beforeAll(async () => {
  await Promise.all([
    ...[import('../charts/HeatCanvas'), import('../charts/BarChart')],
    ...[import('../charts/LineChart'), import('../history/details/Details')],
    import('./HistoryPage'),
  ]);
});

let server: FakeServer;
/** Noon in Japan, on a Thursday. */
const NOON = Date.parse('2026-12-24T03:00:00Z');
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const MONTH = '/sites/1/history/month/2026-11-05';
const YEAR = '/sites/1/history/year/2025-06-01';

let isWide: boolean;
/** Tells every element that is watched whether it is near the screen. */
let come: (isNear: boolean) => void;

const KNOWN: Partial<EnergyItem> = {
  ...{ pv_wh: 1000, house_wh: 400, bought_wh: 100, sold_wh: 250 },
  ...{ charged_wh: 0, discharged_wh: 0, has_data: true, samples: 60 },
};

beforeEach(() => {
  vi.useFakeTimers({ now: NOON, shouldAdvanceTime: false });
  heats.length = 0;
  bars.length = 0;
  isWide = false;
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query.includes('min-width') && isWide,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  const watched = new Set<IntersectionObserverCallback>();
  come = (isIntersecting) => {
    act(() => {
      for (const tell of [...watched]) {
        tell([{ isIntersecting } as IntersectionObserverEntry], {} as IntersectionObserver);
      }
    });
  };
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      readonly tell: IntersectionObserverCallback;
      constructor(tell: IntersectionObserverCallback) {
        this.tell = tell;
      }
      observe() {
        watched.add(this.tell);
      }
      disconnect() {
        watched.delete(this.tell);
      }
    },
  );
  server = new FakeServer();
  server.user = 'alice';
  server.energy = KNOWN;
});

async function pass(ms: number) {
  await act(() => vi.advanceTimersByTimeAsync(ms));
  for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(1));
}

let navigate: (delta: number) => void;
function Address() {
  const go = useNavigate();
  navigate = (delta) => void go(delta);
  const { pathname, search } = useLocation();
  return <div data-testid="address">{pathname + search}</div>;
}

async function open(path: string) {
  render(
    <MemoryRouter initialEntries={[path]}>
      <App store={new SessionStore()} />
      <Address />
    </MemoryRouter>,
  );
  await pass(0);
  come(true);
  await pass(0);
}

const address = () => screen.getByTestId('address').textContent;
const text = (element: Element) => element.textContent?.replace(/\s+/g, ' ') ?? '';
const details = () => screen.getByRole('region', { name: '詳しく' });
const item = (name: string) => within(details()).getByRole('region', { name });
const folded = () => within(details()).getAllByRole('button', { expanded: false }).map(text);
async function press(name: string) {
  fireEvent.click(screen.getByRole('button', { name }));
  await pass(0);
}
/** How often all hours have been asked for. */
const asked = () => server.periods.filter((period) => period.endsWith(' hour')).length;

const HEAT = 'いつ多かったか';
const AVERAGE = '平均的な一日';
const FLOWS = '発電の行き先と消費の元';
const BATTERY = '蓄電池';
const PEAKS = '最大電力';

describe('on a phone', () => {
  it('everything is folded, and nothing more is fetched before it is opened', async () => {
    await open(MONTH);
    expect(folded()).toEqual([HEAT, AVERAGE, FLOWS, BATTERY, PEAKS]);
    expect(asked()).toBe(0);
    await press(FLOWS);
    expect(text(item(FLOWS))).toContain('家で使った分 75 %（自家消費率） 0.7 kWh');
    expect(asked()).toBe(0);
    await press(HEAT);
    await press(AVERAGE);
    // Both are made of the same hours.
    expect(server.periods.filter((period) => period.endsWith(' hour'))).toEqual([
      'energy 2026-11-01 2026-12-01 hour',
    ]);
    await press(HEAT);
    expect(folded()).toEqual([HEAT, BATTERY, PEAKS]);
  });

  it('what is open and chosen stays so on the way to other periods', async () => {
    await open(MONTH);
    await press(HEAT);
    await press('発電');
    await press('前の月');
    expect(address()).toBe('/sites/1/history/month/2026-10-05');
    expect(folded()).not.toContain(HEAT);
    expect(screen.getByRole('button', { name: '発電', pressed: true })).toBeTruthy();
    act(() => navigate(-1));
    await pass(0);
    expect(folded()).not.toContain(HEAT);
  });
});

describe('on a wide screen', () => {
  beforeEach(() => {
    isWide = true;
  });

  it('nothing is folded, and the hours are fetched when one comes near', async () => {
    render(
      <MemoryRouter initialEntries={[YEAR]}>
        <App store={new SessionStore()} />
      </MemoryRouter>,
    );
    await pass(0);
    expect(within(details()).queryAllByRole('button', { expanded: false })).toEqual([]);
    expect(within(details()).getAllByText('読み込んでいます…')).toHaveLength(2);
    come(false);
    await pass(0);
    expect(asked()).toBe(0);
    come(true);
    await pass(0);
    expect(asked()).toBe(1);
    expect(heats.at(-1)?.cells).toHaveLength(8760);
  });

  it.each([
    ['day/2026-12-01', 0],
    ['week/2026-12-01', 0],
    ['all', 1],
  ])('the hours of %s are not there', async (path, hints) => {
    await open(`/sites/1/history/${path}`);
    expect(asked()).toBe(path.startsWith('day') ? 1 : 0);
    expect(within(details()).getAllByRole('heading', { level: 3 }).map(text)).toEqual([
      ...[FLOWS, BATTERY, PEAKS],
    ]);
    expect(within(details()).queryAllByText(/月と年で見られます/)).toHaveLength(hints);
  });

  it('says that the details are only of this period if it is compared', async () => {
    await open(MONTH);
    expect(text(details())).not.toContain('だけの値です');
    await press('前月');
    expect(text(details())).toContain('この月だけの値です。');
    expect(asked()).toBe(1);
  });

  it('fetches the hours of a running period only once another one is over', async () => {
    await open('/sites/1/history/month');
    expect(asked()).toBe(1);
    await pass(30 * MINUTE);
    expect(asked()).toBe(1);
    // At 12:00, that hour has just begun. Its values are complete two minutes after its end.
    await pass(33 * MINUTE);
    expect(asked()).toBe(2);
    expect(text(item(HEAT))).not.toContain('時点');
  });

  it('says from when the hours are if there are no newer ones', async () => {
    await open('/sites/1/history/month');
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await pass(50 * MINUTE);
    expect(text(item(HEAT))).not.toContain('時点');
    await pass(20 * MINUTE);
    expect(text(item(HEAT))).toMatch(/12月24日（木） 12:00 時点/);
  });

  it('says that the hours cannot be fetched, and keeps everything else', async () => {
    const answer = later();
    await open(MONTH);
    server.overrides.set('GET /api/v1/sites/1/energy', answer.wait);
    await press('前の月');
    act(() => answer.answer(failure(500, 'internal')));
    await pass(20_000);
    expect(text(item(HEAT))).toContain('取得できません');
    expect(text(item(AVERAGE))).toContain('取得できません');
    expect(text(item(FLOWS))).toContain('kWh');
  });
});

describe('the hours', () => {
  const slider = () => screen.getByRole('slider', { name: /^日と時刻ごとの/ });
  const value = () => slider().getAttribute('aria-valuetext');
  const key = (key: string) => fireEvent.keyDown(slider(), { key });
  const cells = () => heats.at(-1)?.cells ?? new Int8Array();
  /** Where an hour of a day is on the screen. Each has 10 px in both directions. */
  const at = (day: number, hour: number) => ({
    ...{ clientX: 40 + (day - 0.5) * 10, clientY: (hour + 0.5) * 10 },
  });
  const show = () =>
    vi.spyOn(slider(), 'getBoundingClientRect').mockReturnValue({
      ...{ left: 0, top: 0, width: 300 + 56, height: 240 },
    } as DOMRect);

  beforeEach(() => {
    isWide = true;
    // The 3rd at 19:00 has more than others, and at 20:00, 21:00 it is known in part and not at all.
    server.items = (start, unit) => {
      if (unit !== 'hour') return {};
      const change: Record<string, Partial<EnergyItem>> = {
        '2026-11-03T10:00:00.000Z': { house_wh: 2900 },
        '2026-11-03T11:00:00.000Z': { house_wh: 5000, gap_from: '2026-11-03T08:00:00.000Z' },
        '2026-11-03T12:00:00.000Z': { pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null },
      };
      return change[start] ?? {};
    };
  });

  it('are steps of colour of one amount, which can be chosen', async () => {
    await open(MONTH);
    expect(cells()).toHaveLength(720);
    expect([...cells().slice(2 * 24 + 18, 2 * 24 + 23)]).toEqual([5, 6, -1, -1, 5]);
    expect(text(item(HEAT))).toContain(
      '消費が最も多かった時間は、11月3日（火） 19時～20時の 2.9 kWhです。',
    );
    expect(text(item(HEAT))).toContain('分からない時間です');
    await press('買電');
    expect([...new Set(cells())]).toEqual([2, -1]);
    // The first one, if there are several.
    expect(text(item(HEAT))).toContain(
      '最も多かった時間は、11月1日（日） 0時～1時の 0.1 kWhです。',
    );
    expect(slider().getAttribute('aria-label')).toBe('日と時刻ごとの買電');
  });

  it('are read with the keyboard in both directions', async () => {
    await open(MONTH);
    expect(value()).toBe('11月30日（月） 23時～24時、消費 0.4 kWh');
    key('Home');
    expect(value()).toBe('11月1日（日） 0時～1時、消費 0.4 kWh');
    key('ArrowLeft');
    expect(value()).toBe('11月1日（日） 0時～1時、消費 0.4 kWh');
    key('ArrowRight');
    key('ArrowRight');
    for (let i = 0; i < 19; i++) key('ArrowDown');
    expect(value()).toBe('11月3日（火） 19時～20時、消費 2.9 kWh');
    key('ArrowDown');
    expect(value()).toBe(
      '11月3日（火） 20時～21時、消費 5.0 kWh、測定が途切れていた間の分を含みます。',
    );
    key('ArrowDown');
    expect(value()).toBe('11月3日（火） 21時～22時、測定値がありません。');
    key('ArrowUp');
    key('PageDown');
    expect(value()).toBe('11月10日（火） 20時～21時、消費 0.4 kWh');
    key('PageUp');
    key('PageUp');
    // As far as there are days, in the same hour.
    expect(value()).toBe('11月1日（日） 20時～21時、消費 0.4 kWh');
    key('Enter');
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-11-01');
  });

  it('are passed by four weeks at a time in a year', async () => {
    await open(YEAR);
    key('Home');
    key('PageDown');
    expect(value()).toBe('1月29日（水） 0時～1時、消費 0.4 kWh');
  });

  it('are read with the mouse, and lead to the day', async () => {
    await open(MONTH);
    show();
    fireEvent.pointerMove(slider(), { pointerType: 'mouse', ...at(3, 19) });
    expect(value()).toBe('11月3日（火） 19時～20時、消費 2.9 kWh');
    expect(screen.queryByRole('link', { name: 'この日を表示' })).toBeNull();
    fireEvent.pointerMove(slider(), { pointerType: 'mouse', ...at(12, 2) });
    expect(value()).toBe('11月12日（木） 2時～3時、消費 0.4 kWh');
    fireEvent.pointerDown(slider(), { pointerType: 'mouse', ...at(12, 2) });
    fireEvent.click(slider(), { detail: 1, ...at(12, 2) });
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-11-12');
  });

  it('stay after a finger, which can go on by a day and to it', async () => {
    await open(MONTH);
    show();
    const finger = { pointerType: 'touch', isPrimary: true };
    fireEvent.pointerDown(slider(), { ...finger, ...at(3, 18) });
    fireEvent.pointerUp(slider(), { ...finger, ...at(3, 18) });
    expect(value()).toContain('11月3日（火） 18時');
    const hidden = { hidden: true };
    fireEvent.click(screen.getByRole('button', { name: '次の日', ...hidden }));
    expect(value()).toContain('11月4日（水） 18時');
    fireEvent.click(screen.getByRole('button', { name: '前の日', ...hidden }));
    fireEvent.click(screen.getByRole('button', { name: '前の日', ...hidden }));
    expect(value()).toContain('11月2日（月） 18時');
    fireEvent.click(screen.getByRole('link', { name: 'この日を表示', ...hidden }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-11-02');
  });

  it('end with the present one, which is not over', async () => {
    await open('/sites/1/history/month');
    expect(value()).toBe('12月24日（木） 12時～13時、消費 0.4 kWh、まだ途中です。');
    // Nothing is missing there, and there is no sign for that.
    expect([...cells().slice(23 * 24 + 11, 23 * 24 + 14)]).toEqual([5, -2, -2]);
    expect(text(item(HEAT))).not.toContain('分からない時間です');
  });

  it('say that an amount is not known at all', async () => {
    server.items = () => ({ house_wh: null });
    await open(MONTH);
    expect(text(item(HEAT))).toContain('消費の量が分かる時間はありません。');
    await press('発電');
    expect(cells()).toHaveLength(720);
  });
});

describe('the average day', () => {
  /** Of 7:00, in both charts. */
  const pair = () =>
    bars
      .filter(({ count }) => count === 24)
      .slice(-2)
      .map(({ series }) => series.map(({ values }) => values[7] ?? null));

  it('has weekdays and weekends beside each other', async () => {
    isWide = true;
    server.items = (start, unit) => {
      if (unit !== 'hour') return {};
      const day = new Date(Date.parse(start) + 9 * HOUR).getUTCDay();
      return { house_wh: day === 0 || day === 6 ? 700 : 300 };
    };
    await open(MONTH);
    expect(pair()).toEqual([
      [0.3, 0.7],
      [1, 1],
    ]);
    const all = text(item(AVERAGE));
    expect(all).toContain(
      'この月の平日 21 日分と土日 9 日分の、1 時間ごとの平均です。祝日は平日に数えます。',
    );
    expect(all).not.toContain('除いています');
    const slider = screen.getByRole('slider', { name: '時刻ごとの平均' });
    fireEvent.keyDown(slider, { key: 'Home' });
    expect(slider.getAttribute('aria-valuetext')).toBe(
      '0時～1時、消費（平日） 0.3 kWh、消費（土日） 0.7 kWh、発電（平日） 1.0 kWh、発電（土日） 1.0 kWh',
    );
  });

  it('is not shown for so few days that it would be chance', async () => {
    isWide = true;
    vi.setSystemTime(Date.parse('2026-12-12T03:00:00Z'));
    await open('/sites/1/history/month');
    // The 5th and the 6th, and the morning of the 12th.
    expect(pair()).toEqual([[0.4], [1]]);
    expect(text(item(AVERAGE))).toContain('土日は 5 日分に満たないため、示しません。');
  });

  it('is not there at the start of a month', async () => {
    isWide = true;
    vi.setSystemTime(Date.parse('2026-12-04T03:00:00Z'));
    await open('/sites/1/history/month');
    expect(text(item(AVERAGE))).toContain('平日が 5 日分以上そろうと、表示します。');
  });
});

describe('the battery and the peaks', () => {
  beforeEach(() => {
    isWide = true;
  });
  const facts = (name: string) =>
    [...item(name).querySelectorAll('dl > div')].map((fact) =>
      [...fact.querySelectorAll('dt, dd > span')].map(text),
    );

  it('shows what is known of it', async () => {
    server.energy = { ...KNOWN, samples: 43_200, discharge_capacity_wh: 9540 };
    server.summary = {
      ...{ soc_min: 0, soc_max: 97, empty_minutes: 4320 },
      ...{ efficiency_percent: 90.25, no_efficiency: null },
    };
    await open(MONTH);
    expect(facts(BATTERY).map(([name, value]) => [name, value])).toEqual([
      ['残量の範囲', '0 %～97 %'],
      ['空だった時間', '72 時間'],
      ['充放電の効率', '90.3 %'],
      ['放電可能容量', '9.5 kWh'],
    ]);
    expect(facts(BATTERY)[1]?.[2]).toBe('測定できた時間の 10 %です。');
    expect(facts(BATTERY)[3]?.[2]).toContain('測って確かめたものではありません');
    expect(text(item(BATTERY))).not.toContain('一部欠測');
  });

  it.each([
    ['too_little_charged', /充電した量が少ない/],
    ['disturbed', /機器の交換/],
    ['unknown', /測定値がありません/],
  ] as const)('says why there is no efficiency: %s', async (no_efficiency, reason) => {
    server.summary = { no_efficiency };
    await open(MONTH);
    const [, value, about] = facts(BATTERY)[2] ?? [];
    expect(value).toBe('－');
    expect(about).toMatch(reason);
  });

  it('does not speak of the efficiency of a day', async () => {
    await open('/sites/1/history/day/2026-12-01');
    expect(facts(BATTERY).map(([name]) => name)).not.toContain('充放電の効率');
    expect(facts(BATTERY)).toHaveLength(3);
  });

  it('shows the course of the capacity in a year, and leads to a month', async () => {
    server.items = (start, unit) =>
      unit === 'month'
        ? { discharge_capacity_wh: 10_000 - 100 * new Date(start).getUTCMonth() }
        : {};
    await open(YEAR);
    expect(text(item(BATTERY))).toContain('1月は 8.9 kWh、12月は 9.0 kWhでした。');
    expect(text(item(BATTERY))).not.toContain('途中で機器を交換しています');
    const slider = screen.getByRole('slider', { name: '放電可能容量' });
    expect(slider.getAttribute('aria-valuetext')).toBe('12月、放電可能容量 9.0 kWh');
    fireEvent.keyDown(slider, { key: 'Home' });
    fireEvent.keyDown(slider, { key: 'Enter' });
    await pass(0);
    expect(address()).toBe('/sites/1/history/month/2025-01-01');
  });

  it('has no course of a month', async () => {
    server.items = () => ({ discharge_capacity_wh: 9000 });
    await open(MONTH);
    expect(screen.queryByRole('slider', { name: '放電可能容量' })).toBeNull();
  });

  it('shows the peaks as exactly as they are known, and leads to the day', async () => {
    server.summary = {
      house_power_max: { power_w: 4012, at: '2026-11-21T09:32:00Z', step_s: 60 },
      pv_power_max: { power_w: 3140, at: '2026-11-02T14:00:00Z', step_s: 3600 },
    };
    await open(MONTH);
    expect(facts(PEAKS)).toEqual([
      ['消費', '4.01 kW', '11月21日（土） 18:32'],
      ['発電', '3.14 kW', '11月2日（月） 23:00～24:00'],
    ]);
    expect(text(item(PEAKS))).toContain('時刻はこの範囲までしか');
    fireEvent.click(within(item(PEAKS)).getByRole('link', { name: /11月21日/ }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-11-21');
  });

  it('does not take no generation for a peak', async () => {
    server.summary = {
      house_power_max: null,
      pv_power_max: { power_w: 0, at: '2026-12-01T00:00:00Z', step_s: 900 },
      is_partial: true,
    };
    await open('/sites/1/history/day/2026-12-01');
    expect(facts(PEAKS)).toEqual([
      ['消費', '－', '測定値がありません。'],
      ['発電', '－', '発電はありませんでした。'],
    ]);
    expect(text(item(PEAKS))).not.toContain('時刻はこの範囲');
    expect(text(item(PEAKS))).toContain('一部欠測');
    expect(text(item(BATTERY))).toContain('一部欠測');
  });

  it('has no link from a day to itself', async () => {
    server.summary = {
      house_power_max: { power_w: 900, at: '2026-12-01T00:00:00Z', step_s: 900 },
    };
    await open('/sites/1/history/day/2026-12-01');
    expect(facts(PEAKS)[0]).toEqual(['消費', '0.90 kW', '9:00～9:15']);
    expect(within(item(PEAKS)).queryByRole('link')).toBeNull();
  });
});

it('puts the comparison at the top if there is nothing else to say', async () => {
  server.energy = { ...KNOWN, samples: 43_200 };
  await open(MONTH);
  const isHidden = () => screen.getByRole('region', { name: 'この月の合計' }).className;
  const before = isHidden();
  await press('前月');
  expect(isHidden()).not.toBe(before);
  // With a note about it, it stays.
  server.energy = { ...KNOWN, samples: 43_200, resets: 1 };
  await press('前の月');
  expect(isHidden()).toBe(before);
});
