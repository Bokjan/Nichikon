import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, useLocation, useNavigate } from 'react-router';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { EnergyItem } from '../api/client';
import type { HeatCanvasProps } from '../charts/HeatCanvas';
import type { Bars } from '../charts/option';
import { SessionStore } from '../session/store';
import { come } from '../test/near';
import { compareWith } from '../test/page';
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
/** Paper is narrow. */
let isPrinting: boolean;
const changes = new Set<() => void>();

const KNOWN: Partial<EnergyItem> = {
  ...{ pv_wh: 1000, house_wh: 400, bought_wh: 100, sold_wh: 250 },
  ...{ charged_wh: 0, discharged_wh: 0, has_data: true, samples: 60 },
};

beforeEach(() => {
  vi.useFakeTimers({ now: NOON, shouldAdvanceTime: false });
  heats.length = 0;
  bars.length = 0;
  isWide = false;
  isPrinting = false;
  changes.clear();
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: isPrinting ? query === 'print' : query.includes('min-width') && isWide,
    addEventListener: (_: string, tell: () => void) => void changes.add(tell),
    removeEventListener: (_: string, tell: () => void) => void changes.delete(tell),
  }));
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

const HEAT = '多かった時間帯';
const AVERAGE = '平均的な一日';
const FLOWS = '発電と消費の内訳';
const BATTERY = '蓄電池';
const PEAKS = '最大電力';

describe('on a phone', () => {
  it('everything is folded, and nothing more is fetched before it is opened', async () => {
    await open(MONTH);
    expect(folded()).toEqual([HEAT, AVERAGE, FLOWS, PEAKS, BATTERY]);
    expect(asked()).toBe(0);
    await press(FLOWS);
    expect(text(item(FLOWS))).toContain(
      '直接使った分 75% 0.7 kWh充電 0% 0.0 kWh売電 25% 0.3 kWh自家消費率 75%（直接使った分と充電） 0.7 kWh',
    );
    expect(asked()).toBe(0);
    await press(HEAT);
    await press(AVERAGE);
    // Both are made of the same hours.
    expect(server.periods.filter((period) => period.endsWith(' hour'))).toEqual([
      'energy 2026-11-01 2026-12-01 hour',
    ]);
    await press(HEAT);
    expect(folded()).toEqual([HEAT, PEAKS, BATTERY]);
  });

  it('the parts of the generated energy are left open if more was charged than there was', async () => {
    server.energy = { ...KNOWN, charged_wh: 800 };
    await open(MONTH);
    await press(FLOWS);
    expect(text(item(FLOWS))).toContain(
      '直接使った分 － 充電 － 売電 25% 0.3 kWh自家消費率 75%（直接使った分と充電） 0.7 kWh',
    );
    expect(text(item(FLOWS))).toContain('充電と売電の合計が発電を上回ったため');
    expect(item(FLOWS).querySelectorAll('[data-unknown]')).toHaveLength(1);
  });

  it('what a week does not have is neither shown nor fetched, although it was opened before', async () => {
    await open(MONTH);
    await press(AVERAGE);
    expect(asked()).toBe(1);
    await press('週');
    expect(address()).toContain('/week/');
    expect(folded()).toEqual([HEAT, FLOWS, PEAKS, BATTERY]);
    expect(asked()).toBe(1);
    await press(HEAT);
    expect(asked()).toBe(2);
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
    // Paper does not have these two.
    const coming = () => [...details().querySelectorAll('[data-coming]')];
    expect(coming()).toEqual([item(HEAT), item(AVERAGE)]);
    come(false);
    await pass(0);
    expect(asked()).toBe(0);
    come(true);
    await pass(0);
    expect(asked()).toBe(1);
    expect(heats.at(-1)?.cells).toHaveLength(8760);
  });

  it.each([
    ['day/2026-12-01', [], 1, null],
    ['week/2026-12-01', [HEAT], 1, null],
    ['month/2026-12-01', [HEAT, AVERAGE], 1, null],
    [
      'all',
      [],
      0,
      '「多かった時間帯」は週・月・年、「平均的な一日」は月・年を選ぶと表示されます。',
    ],
  ])(
    '%s has what there are enough hours for, and not too many',
    async (path, names, count, hint) => {
      await open(`/sites/1/history/${path}`);
      expect(asked()).toBe(count);
      expect(within(details()).getAllByRole('heading', { level: 3 }).map(text)).toEqual([
        ...[...names, FLOWS, PEAKS, BATTERY],
      ]);
      const hints = within(details()).queryAllByText(/選ぶと表示されます/);
      expect(hints.map(text)).toEqual(hint === null ? [] : [hint]);
    },
  );

  it('everything stays open on paper', async () => {
    await open(MONTH);
    const print = (isNow: boolean) => {
      isPrinting = isNow;
      act(() => changes.forEach((tell) => void tell()));
    };
    print(true);
    expect(within(details()).queryAllByRole('button', { expanded: false })).toEqual([]);
    expect(text(item(FLOWS))).toContain('kWh');
    // The charts are as wide as they were painted.
    expect(item(FLOWS).parentElement?.dataset.wide).toBe('true');
    print(false);
    isWide = false;
    act(() => changes.forEach((tell) => void tell()));
    expect(folded()).toHaveLength(5);
  });

  it('says that the details are only of this period if it is compared', async () => {
    await open(MONTH);
    expect(text(details())).not.toContain('だけの値です');
    compareWith('前月');
    await pass(0);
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

  it('takes hours that cannot be out of date yet from before', async () => {
    await open('/sites/1/history/month');
    await press('前の月');
    expect(asked()).toBe(2);
    await pass(10 * MINUTE);
    await press('次の月');
    expect(asked()).toBe(2);
    await press('前の月');
    await pass(55 * MINUTE);
    const before = asked();
    await press('次の月');
    expect(asked()).toBe(before + 1);
  });

  it('says from when the hours are if there are no newer ones', async () => {
    await open('/sites/1/history/month');
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await pass(50 * MINUTE);
    expect(text(item(HEAT))).not.toContain('時点');
    await pass(20 * MINUTE);
    expect(text(item(HEAT))).toMatch(/12月24日（木） 12:00時点/);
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

  it('say how much the colours are, in numbers', async () => {
    server.items = () => ({ house_wh: 1700 });
    // The style sheets are not loaded here.
    const style = document.documentElement.style;
    style.setProperty('--house-shades', '#0 #1 #2 #3 #4 #5 #6');
    await open(MONTH);
    style.removeProperty('--house-shades');
    const legend = [...item(HEAT).querySelectorAll('[style*="--shade"]')].map(text);
    expect(legend).toEqual(['0', '', '0.3', '0.6', '0.9', '1.2', '1.5～']);
    expect(text(item(HEAT))).toContain(
      '色は6段階で、0.3 kWhごとに濃くなります。最も濃い色は1.5 kWh以上です。',
    );
  });

  it('are marked where they are, and end where there is nothing more', async () => {
    server.items = () => ({});
    server.extent = { first_day: '2026-11-05', last_day: '2026-12-24' };
    await open(MONTH);
    // Nothing before the first reading: in the test server, all of them have one.
    expect(slider().getAttribute('aria-valuemin')).toBe('0');
    expect(slider().getAttribute('aria-valuemax')).toBe('719');
    key('End');
    const mark = () => (document.querySelector('[data-kind=cell]') as HTMLElement).style;
    expect([mark().top, mark().height]).toEqual(['14.375rem', '0.625rem']);
    key('Home');
    expect(mark().top).toBe('0rem');
    key('ArrowDown');
    expect(mark().top).toBe('0.625rem');
  });

  it('begin with the first reading of a home', async () => {
    server.extent = { first_day: '2026-11-05', last_day: '2026-12-24' };
    server.items = (start, unit) =>
      unit === 'hour' && start < '2026-11-05T04:00:00'
        ? {
            pv_wh: null,
            house_wh: null,
            bought_wh: null,
            sold_wh: null,
            has_data: false,
            samples: 0,
          }
        : {};
    await open(MONTH);
    expect(slider().getAttribute('aria-valuemin')).toBe(String(4 * 24 + 13));
    key('Home');
    expect(value()).toContain('11月5日（木） 13時');
  });

  it('have the days of the weeks or the months below them', async () => {
    await open(MONTH);
    const below = () => {
      const map = slider().parentElement?.nextElementSibling as Element;
      return [...map.children].map((label) => text(label));
    };
    expect(below()).toEqual(['2日', '9日', '16日', '23日', '30日']);
    await press('年');
    expect(below()).toEqual(Array.from({ length: 12 }, (_, month) => String(month + 1)));
  });

  it('keep the values on their side while a finger goes on by days', async () => {
    await open(MONTH);
    show();
    const finger = { pointerType: 'touch', isPrimary: true };
    const side = () => document.querySelector('[data-kind=cell]')?.parentElement?.dataset.side;
    const touch = (day: number) => {
      fireEvent.pointerDown(slider(), { ...finger, ...at(day, 5) });
      fireEvent.pointerUp(slider(), { ...finger, ...at(day, 5) });
    };
    touch(15);
    expect(side()).toBe('right');
    const next = () =>
      fireEvent.click(screen.getByRole('button', { name: '次の日', hidden: true }));
    next();
    next();
    next();
    expect(value()).toContain('11月18日');
    expect(side()).toBe('right');
    // Where the finger comes down again, there is a new one.
    touch(20);
    expect(side()).toBe('left');
  });

  it('are not there yet in the first hour of a home', async () => {
    const none = {
      pv_wh: null,
      house_wh: null,
      bought_wh: null,
      sold_wh: null,
      has_data: false,
      samples: 0,
    };
    server.extent = { first_day: '2026-12-24', last_day: '2026-12-24' };
    server.items = (start) => (start < '2026-12-24T03:00:00' ? none : {});
    await open('/sites/1/history/month');
    expect(text(item(HEAT))).toContain('最初の1時間の測定が終わると表示されます。');
    expect(text(item(AVERAGE))).toContain('平日が5日分そろうと表示されます。今はまだありません。');
  });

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
      '消費が最も多かったのは、11月3日（火）の19時～20時で、2.9 kWhです。',
    );
    expect(text(item(HEAT))).toContain('分からない時間です');
    await press('買電');
    expect([...new Set(cells())]).toEqual([2, -1]);
    // Many hours have the same, and some are not known.
    expect(text(item(HEAT))).toContain(
      '量が分かる時間の中で、1時間の買電の最大は0.1 kWhで、718回ありました。',
    );
    expect(text(item(HEAT))).not.toContain('平均すると');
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
      '11月3日（火） 20時～21時、消費 5.0 kWh、測定が途切れていた間の分も含まれています。',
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

  it('of a week have each day below them, and are passed by two days at a time', async () => {
    await open('/sites/1/history/week/2026-11-05');
    // From Monday on.
    expect(asked()).toBe(1);
    expect(server.periods).toContain('energy 2026-11-02 2026-11-09 hour');
    expect(cells()).toHaveLength(7 * 24);
    const labels = slider().parentElement?.nextElementSibling as Element;
    expect([...labels.children].map((label) => text(label))).toEqual([
      '2月',
      '3火',
      '4水',
      '5木',
      '6金',
      '7土',
      '8日',
    ]);
    expect(text(item(HEAT))).toContain('この週の消費を、日と時刻ごとに');
    expect(text(item(HEAT))).toContain('11月3日（火）の19時～20時で、2.9 kWhです。');
    key('Home');
    expect(value()).toBe('11月2日（月） 0時～1時、消費 0.4 kWh');
    key('PageDown');
    expect(value()).toBe('11月4日（水） 0時～1時、消費 0.4 kWh');
    for (let i = 0; i < 9; i++) key('ArrowRight');
    expect(value()).toBe('11月8日（日） 0時～1時、消費 0.4 kWh');
    key('Enter');
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-11-08');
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

  it('has a place as high as its charts before they come', async () => {
    isWide = true;
    const heights = () =>
      [...item(AVERAGE).querySelectorAll<HTMLElement>('[style*=height]')]
        .map(({ style }) => style.height)
        .filter((height) => height !== '');
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await open(MONTH);
    // With the legends, and with the hours below.
    expect(heights()).toEqual(['20.5rem']);
    server.overrides.clear();
    await pass(60_000);
    expect(heights()).toEqual(['1.5rem', '8rem', '1.5rem', '8rem']);
  });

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
      'この月の平日21日分と土日9日分の、1時間ごとの平均です。祝日は平日に含めています。',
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
    expect(text(item(AVERAGE))).toContain('土日は5日分に満たないため、表示していません。');
  });

  it('is not there at the start of a month', async () => {
    isWide = true;
    vi.setSystemTime(Date.parse('2026-12-04T03:00:00Z'));
    await open('/sites/1/history/month');
    expect(text(item(AVERAGE))).toContain('平日が5日分そろうと表示されます。今は最大4日分です。');
  });
});

describe('what is usual before all hours have enough days', () => {
  beforeEach(() => {
    isWide = true;
    server.items = (start, unit) => {
      const hour = new Date(Date.parse(start) + 9 * HOUR).getUTCHours();
      return unit === 'hour' ? { house_wh: { 3: 1100, 18: 1300 }[hour] ?? 300 } : {};
    };
  });

  it('says nothing that the missing ones could contradict', async () => {
    // A Monday: until 10:00, there are five weekdays, and four later.
    vi.setSystemTime(Date.parse('2026-12-07T01:05:00Z'));
    await open('/sites/1/history/month');
    const all = text(item(AVERAGE));
    expect(all).not.toContain('最も多い');
    expect(all).toContain('まだ途中です。5日分そろった時刻から表示します。');
    expect(all).toContain('この月の平日最大5日分と土日2日分の');
    // All days together have enough.
    expect(text(item(HEAT))).toContain('平均すると18時～19時が最も多く');
  });

  it('says it once they have', async () => {
    vi.setSystemTime(Date.parse('2026-12-08T01:05:00Z'));
    await open('/sites/1/history/month');
    const all = text(item(AVERAGE));
    expect(all).toContain('消費が最も多い時間帯は、平日が18時～19時（1.3 kWh）です。');
    expect(all).not.toContain('途中');
  });

  it('does not promise more for a period that is over', async () => {
    server.extent = { first_day: '2026-11-24', last_day: '2026-12-24' };
    const none = {
      pv_wh: null,
      house_wh: null,
      bought_wh: null,
      sold_wh: null,
      has_data: false,
      samples: 0,
    };
    server.items = (start) => (start < '2026-11-24T01:00:00' ? none : {});
    await open(MONTH);
    expect(text(item(AVERAGE))).toContain('5日分に満たない時刻は表示していません。');
    expect(text(item(AVERAGE))).toContain('最大5日分');
  });

  it('has no average of a last week, and does not promise one', async () => {
    server.extent = { first_day: '2026-11-26', last_day: '2026-12-24' };
    const none = {
      pv_wh: null,
      house_wh: null,
      bought_wh: null,
      sold_wh: null,
      has_data: false,
      samples: 0,
    };
    server.items = (start) => (start < '2026-11-26T01:00:00' ? none : {});
    await open(MONTH);
    expect(text(item(AVERAGE))).toContain('平日が5日分に満たないため、表示できません。');
  });

  it('has a scale of its own for large amounts', async () => {
    server.items = () => ({ house_wh: 4300, pv_wh: 0 });
    await open(MONTH);
    const scales = bars.filter(({ count }) => count === 24).slice(-2);
    expect(scales.map(({ scale }) => scale.max)).toEqual([6, 1]);
    expect(text(item(AVERAGE))).not.toContain('最も多い');
  });
});

describe('the bars of what went where', () => {
  it.each([
    [0, 1],
    [6600, 2],
    [300_000, 2],
  ])('have a part for everything that is not nothing: %s', async (sold_wh, count) => {
    server.energy = { ...KNOWN, pv_wh: 1_000_000, sold_wh };
    await open(MONTH);
    if (!isWide) fireEvent.click(within(item(FLOWS)).getByRole('button'));
    const parts = [...item(FLOWS).querySelectorAll('[data-place][style]')];
    expect(parts.filter((part) => part.parentElement === parts[0]?.parentElement)).toHaveLength(
      count,
    );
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
    server.energy = { ...KNOWN, samples: 43_200, discharge_capacity_wh: 9540, health_last: 98 };
    server.summary = {
      ...{ soc_min: 0, soc_max: 97, empty_minutes: 4320 },
      ...{ efficiency_percent: 90.25, no_efficiency: null },
    };
    await open(MONTH);
    expect(facts(BATTERY).map(([name, value]) => [name, value])).toEqual([
      ['残量の範囲', '0%～97%'],
      ['空だった時間', '72時間'],
      ['充放電の効率', '90.3%'],
      ['放電可能容量', '9.5 kWh'],
      ['電池の健康度', '98%'],
    ]);
    expect(facts(BATTERY)[1]?.[2]).toBe('測定できた時間の10%です。');
    expect(facts(BATTERY)[3]?.[2]).toContain('実際に測ったものではありません');
    expect(facts(BATTERY)[4]?.[2]).toContain('機器が計算した、期間内の最後の値です');
    expect(text(item(BATTERY))).not.toContain('一部欠測');
  });

  it('does not make up a state of health', async () => {
    await open(MONTH);
    expect(facts(BATTERY)[4]?.slice(0, 2)).toEqual(['電池の健康度', '－']);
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
    // Nothing more comes in a month that is over.
    expect(about).not.toContain('まだ');
  });

  it('says that there may still be an efficiency in a period that goes on', async () => {
    server.summary = { no_efficiency: 'too_little_charged' };
    await open('/sites/1/history/month');
    expect(facts(BATTERY)[2]?.[2]).toContain('まだ少ないため、正確に計算できません');
  });

  it('does not speak of the efficiency of a day', async () => {
    await open('/sites/1/history/day/2026-12-01');
    expect(facts(BATTERY).map(([name]) => name)).not.toContain('充放電の効率');
    expect(facts(BATTERY)).toHaveLength(4);
  });

  it('shows the course of the capacity in a year, and leads to a month', async () => {
    server.items = (start, unit) =>
      unit === 'month'
        ? { discharge_capacity_wh: 10_000 - 100 * new Date(start).getUTCMonth() }
        : {};
    await open(YEAR);
    expect(text(item(BATTERY))).toContain('1月は8.9 kWh、12月は9.0 kWhでした。');
    expect(text(item(BATTERY))).not.toContain('途中で機器を交換しています');
    const slider = screen.getByRole('slider', { name: '放電可能容量' });
    expect(slider.getAttribute('aria-valuetext')).toBe('12月、放電可能容量 9.0 kWh');
    fireEvent.keyDown(slider, { key: 'Home' });
    fireEvent.keyDown(slider, { key: 'Enter' });
    await pass(0);
    expect(address()).toBe('/sites/1/history/month/2025-01-01');
  });

  it('shows the course of the state of health in a year only if it has changed', async () => {
    let lost = 1;
    server.items = (start, unit) =>
      unit === 'month'
        ? {
            discharge_capacity_wh: 9000,
            // The last months of the year have lost something.
            health_last: 100 - (start > '2025-08' ? lost : 0),
          }
        : {};
    await open(YEAR);
    expect(text(item(BATTERY))).toContain('1月は100%、12月は99%でした。');
    const slider = screen.getByRole('slider', { name: '電池の健康度' });
    expect(slider.getAttribute('aria-valuetext')).toBe('12月、電池の健康度 99%');
    const health = bars.filter(({ series }) => series[0]?.values.at(-1) === 99);
    expect(health.at(-1)?.scale).toEqual({ max: 100, interval: 50 });
    cleanup();

    lost = 0;
    await open(YEAR);
    expect(screen.getByRole('slider', { name: '放電可能容量' })).toBeDefined();
    expect(screen.queryByRole('slider', { name: '電池の健康度' })).toBeNull();
  });

  it('leaves out years below it where there is no room, but never the last', async () => {
    server.extent = { first_day: '2017-05-01', last_day: '2026-12-24' };
    const none = { pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null };
    server.items = (start) =>
      start < '2016-12-31T15:00:00'
        ? { ...none, charged_wh: null, discharged_wh: null, has_data: false, samples: 0 }
        : { discharge_capacity_wh: 9000 };
    await open('/sites/1/history/all');
    const labels = [...item(BATTERY).querySelectorAll<HTMLElement>('[data-level]')];
    const always = labels.filter(({ dataset }) => dataset.level === '0').map(text);
    expect(labels).toHaveLength(10);
    expect(always).toEqual(['2018', '2022', '2026']);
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
    expect(text(item(PEAKS))).toContain('時刻がこの範囲までしか');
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
      ['発電', '－', '測定できた範囲では、発電はありませんでした。'],
    ]);
    expect(text(item(PEAKS))).not.toContain('時刻がこの範囲');
    expect(text(item(PEAKS))).toContain('一部欠測');
    expect(text(item(BATTERY))).toContain('一部欠測');
  });

  it.each([
    [40, false, '発電はありませんでした。'],
    // While nobody measured, the counter went on.
    [22_400, false, '測定できた範囲では、発電はありませんでした。'],
    [null, false, '測定できた範囲では、発電はありませんでした。'],
    [0, true, '測定できた範囲では、発電はありませんでした。'],
  ])('says that there was no generation only if the counter agrees: %s', async (...given) => {
    const [pv_wh, is_partial, about] = given;
    server.energy = { ...KNOWN, pv_wh };
    server.summary = {
      ...{ pv_power_max: { power_w: 0, at: '2026-12-01T00:00:00Z', step_s: 900 }, is_partial },
    };
    await open('/sites/1/history/day/2026-12-01');
    expect(facts(PEAKS)[1]).toEqual(['発電', '－', about]);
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
  compareWith('前月');
  await pass(0);
  expect(isHidden()).not.toBe(before);
  // With a note about it, it stays.
  server.energy = { ...KNOWN, samples: 43_200, resets: 1 };
  await press('前の月');
  expect(isHidden()).toBe(before);
});
