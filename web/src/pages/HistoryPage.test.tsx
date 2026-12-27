import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, useLocation, useNavigate } from 'react-router';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { EnergyItem, Periods } from '../api/client';
import { PLOT, WIDE_LEFT } from '../charts/geometry';
import type { Bars, Lines } from '../charts/option';
import { withUnit } from '../format';
import { HOLD_MS } from '../history/useShown';
import { SessionStore } from '../session/store';
import { mark, pushWheel, release, turnWheel, zoomTo } from '../test/drag';
import { FakeEventSource } from '../test/eventSource';
import {
  chooseIn,
  compareList,
  compareWith,
  control,
  homeLink,
  optionsOf,
  setVisibility,
} from '../test/page';
import {
  energyOf,
  FakeServer,
  failure,
  HOME,
  json,
  later,
  powerOf,
  summaryOf,
} from '../test/server';

// jsdom has no canvas. What a chart gets is all that is looked at here.
const { drawn, bars } = vi.hoisted(() => ({ drawn: [] as Lines[], bars: [] as Bars[] }));
vi.mock('../charts/LineChart', async () => {
  const { memo } = await import('react');
  return {
    default: memo((lines: Lines) => {
      drawn.push(lines);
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

// They have tests of their own, in details.test.tsx.
vi.mock('../history/details/Details', () => ({ default: () => null }));

let server: FakeServer;
/** Noon in Japan, on a Thursday. */
const NOON = Date.parse('2026-12-24T03:00:00Z');
const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;

// Loading them takes real time, for which the tests do not wait.
beforeAll(async () => {
  await Promise.all([import('../charts/LineChart'), import('../charts/BarChart')]);
  await import('./HistoryPage');
});

const KNOWN: Partial<EnergyItem> = {
  pv_wh: 12_340,
  house_wh: 10_000,
  bought_wh: 2_500,
  sold_wh: 3_085,
  charged_wh: 4_000,
  discharged_wh: 3_500,
  has_data: true,
  samples: 1440,
};
const POWER = {
  pv_power_w: [0, 1500, null, 2000],
  house_power_w: [500, 400, null, -3],
  grid_power_w: [-500, 1000, null, -2500],
  battery_power_w: [0, 800, null, -1500],
  soc_percent: [40, 41, null, 42],
};

beforeEach(() => {
  vi.useFakeTimers({ now: NOON, shouldAdvanceTime: false });
  drawn.length = 0;
  bars.length = 0;
  server = new FakeServer();
  server.user = 'alice';
  server.energy = KNOWN;
  server.power = POWER;
});

/** Lets time pass. Answers arrive in several steps, each of which takes a moment. */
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

async function open(path = '/sites/1/history') {
  render(
    <MemoryRouter initialEntries={[path]}>
      <App store={new SessionStore()} />
      <Address />
    </MemoryRouter>,
  );
  await pass(0);
  screen.getByRole('heading', { level: 1 });
}

const address = () => screen.getByTestId('address').textContent;
const button = (name: string | RegExp) => screen.getByRole('button', { name });
async function press(name: string | RegExp) {
  const element = button(name);
  element.focus();
  fireEvent.click(element);
  await pass(0);
}
const beOnPhone = () =>
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
const openDialog = () => document.querySelector<HTMLDialogElement>('dialog[open]');
/** Of the dialog that is open. The others are there as well, but nobody can see them. */
const dateField = () =>
  within(openDialog() as HTMLElement).getByLabelText<HTMLInputElement>('日付');
const isOff = (name: string) => button(name).getAttribute('aria-disabled') === 'true';
/** The period that the screen says to be about. */
const title = () => button(/(日付|月|年)を選ぶ$/).textContent;
const text = (element: Element) => element.textContent?.replace(/\s+/g, ' ') ?? '';
const section = (name: string | RegExp) => text(screen.getByRole('region', { name }));
const totals = () => section(/の合計$/);

const course = () => section('推移');
const rows = () =>
  within(screen.getByRole('table', { name: /ごとの電力量/ }))
    .getAllByRole('row')
    .map((row) => [...row.children].map(text));
const notices = () =>
  screen
    .getAllByRole('status')
    .map(text)
    .filter((text) => /履歴を/.test(text));
const value = () => screen.getByRole('slider').getAttribute('aria-valuetext');

describe('the place of the charts', () => {
  const heights = () =>
    [
      ...screen
        .getByRole('region', { name: '推移' })
        .querySelectorAll<HTMLElement>('[style*=height]'),
    ]
      .map(({ style }) => style.height)
      .filter((height) => height !== '')
      .map(Number.parseFloat);
  /** With the legend above each of them. */
  const LEGEND = 1.5;

  it.each([
    ['day/2026-12-20', [11, 8.5, 8.5, 7.25]],
    ['day/2026-12-20?compare=previous', [8.5, 8.5, 8.5, 8.5, 7.25]],
    ['month/2026-11-01', [11, 8.5, 8.5]],
    ['month/2026-11-01?compare=previous', [8.5, 8.5, 8.5, 8.5]],
  ])('is as high as they are before they come: %s', async (path, all) => {
    const what = path.startsWith('day') ? 'power' : 'energy';
    server.overrides.set(`GET /api/v1/sites/1/${what}`, () => failure(500, 'internal'));
    await open(`/sites/1/history/${path}`);
    const parts = all.flatMap((height) => [LEGEND, height]);
    expect(heights()).toEqual([parts.reduce((a, b) => a + b)]);
    server.overrides.clear();
    await pass(MINUTE);
    expect(heights()).toEqual(parts);
  });
});

describe('the address', () => {
  it('leads to the present day without a date', async () => {
    await open('/sites/1');
    fireEvent.click(screen.getAllByRole('link', { name: '履歴' })[0] as HTMLElement);
    await pass(0);
    expect(address()).toBe('/sites/1/history');
    expect(title()).toBe('2026年12月24日（木）');
    expect(server.periods.slice(-4).sort()).toEqual([
      'energy 2026-12-24 2026-12-25 hour',
      'periods 2026-12-24 2026-12-25',
      'power 2026-12-24 2026-12-25',
      'summary 2026-12-24 2026-12-25',
    ]);
    expect(document.title).toBe('2026年12月24日（木） 自宅の履歴 - ひだまり');
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
    for (const link of screen.getAllByRole('link', { name: '履歴' })) {
      expect(link.getAttribute('aria-current')).toBe('page');
    }
    // This screen does not make the collector read the device more often.
    expect(FakeEventSource.open).toHaveLength(0);
  });

  it('has the kind of period and the date', async () => {
    await open('/sites/1/history/week/2026-12-06');
    // A Sunday belongs to the week that began on the Monday before.
    expect(title()).toBe('2026年11月30日（月）～12月6日（日）');
    expect(server.periods.sort()).toEqual([
      'energy 2026-11-30 2026-12-07 day',
      'periods 2026-11-30 2026-12-07',
      'power 2026-11-30 2026-12-07',
      'summary 2026-11-30 2026-12-07',
    ]);
    expect(button('週').getAttribute('aria-pressed')).toBe('true');
  });

  it.each(['day/2026-02-30', 'day/2026-1-1', 'decade/2026-12-24', '2026-12-24', 'day/0001-01-01'])(
    'says so if it means nothing: %s',
    async (end) => {
      await open(`/sites/1/history/${end}`);
      expect(screen.getByRole('heading', { level: 1 }).textContent).toContain('この期間は');
      expect(server.periods).toEqual([]);
      fireEvent.click(screen.getByRole('link', { name: '今日の履歴を表示' }));
      await pass(0);
      expect(title()).toBe('2026年12月24日（木）');
    },
  );

  it('says of a day that has not come yet that it has not, and asks for nothing', async () => {
    await open('/sites/1/history/day/2026-12-25');
    expect(screen.getByText('この日はまだ始まっていません')).toBeDefined();
    expect(server.periods).toEqual([]);
    expect([isOff('次の日'), isOff('前の日'), isOff('今日')]).toEqual([true, false, false]);
    await press('前の日');
    expect(address()).toBe('/sites/1/history/day/2026-12-24');
  });

  it('is kept by the back button', async () => {
    await open('/sites/1/history/day/2026-12-20');
    await press('前の日');
    await press('週');
    expect(address()).toBe('/sites/1/history/week/2026-12-19');
    act(() => navigate(-1));
    await pass(0);
    expect(title()).toBe('2026年12月19日（土）');
    act(() => navigate(-1));
    await pass(0);
    expect(title()).toBe('2026年12月20日（日）');
  });

  it('is kept when another home is chosen', async () => {
    await open('/sites/1/history/week/2026-12-06');
    fireEvent.click(homeLink('実家'));
    await pass(0);
    expect(address()).toBe('/sites/2/history/week/2026-12-06');
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('実家の履歴');
  });

  it('has the home that is shown first the next time', async () => {
    await open('/sites/2/history');
    cleanup();
    await open('/');
    expect(address()).toBe('/sites/2');
  });

  it('of a home that is not in the list shows nothing', async () => {
    await open('/sites/9/history');
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('住まいが見つかりません');
  });
});

describe('moving', () => {
  it('goes by one period, and keeps the focus where it is', async () => {
    await open('/sites/1/history/day/2026-12-01');
    await press('前の日');
    expect(address()).toBe('/sites/1/history/day/2026-11-30');
    expect(document.activeElement).toBe(button('前の日'));
    // Nothing else says what has changed.
    const said = screen.getAllByRole('status').map(text);
    expect(said).toContain('2026年11月30日（月）');
    await press('次の日');
    await press('次の日');
    expect(title()).toBe('2026年12月2日（水）');
    await press('週');
    await press('前の週');
    expect(address()).toBe('/sites/1/history/week/2026-11-25');
    // The day is still the same one of the week.
    await press('日');
    expect(title()).toBe('2026年11月25日（水）');
  });

  it('counts several quick presses, although the first answer is not there', async () => {
    await open('/sites/1/history/day/2026-12-20');
    for (const what of ['power', 'summary', 'energy']) {
      server.overrides.set(`GET /api/v1/sites/1/${what}`, later().wait);
    }
    for (let i = 0; i < 3; i++) act(() => button('前の日').click());
    expect(address()).toBe('/sites/1/history/day/2026-12-17');
  });

  it('has its buttons in the order in which they are on the screen', async () => {
    await open('/sites/1/history/day/2026-12-20');
    const bar = button('日').parentElement?.parentElement as HTMLElement;
    expect(within(bar).getAllByRole('button').map(text)).toEqual([
      '日',
      '週',
      '月',
      '年',
      '全期間',
      '今日',
      '',
      '2026年12月20日（日）',
      '',
      ...['グラフ', '表'],
    ]);
    // Between them, although it is no button.
    const [last, view] = [button('次の日'), button('グラフ')];
    expect(last.compareDocumentPosition(compareList())).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(view.compareDocumentPosition(compareList())).toBe(Node.DOCUMENT_POSITION_PRECEDING);
  });

  it('keeps the same room for every title of a kind, so that the arrows stay', async () => {
    const room = () => document.querySelector('[data-longest]')?.getAttribute('data-longest');
    await open('/sites/1/history/week/2026-01-05');
    await press('前の週');
    expect(title()).toBe('2025年12月29日（月）～2026年1月4日（日）');
    expect(room()).toBe('2026年12月28日（月）～2027年1月3日（日）');
    await press('次の週');
    expect(room()).toBe('2026年12月28日（月）～2027年1月3日（日）');
    await press('日');
    expect(room()).toBe('2026年12月28日（月）');
  });

  it('ends at the present', async () => {
    await open('/sites/1/history/day/2026-12-23');
    expect([isOff('次の日'), isOff('今日')]).toEqual([false, false]);
    await press('次の日');
    expect([isOff('次の日'), isOff('今日')]).toEqual([true, true]);
    await press('次の日');
    expect(address()).toBe('/sites/1/history/day/2026-12-24');
  });

  it('chooses today, and not a later day of the present week', async () => {
    // A Sunday, and a week later has not come yet.
    await open('/sites/1/history/week/2026-12-20');
    await press('次の週');
    expect(address()).toBe('/sites/1/history/week/2026-12-24');
    expect(isOff('次の週')).toBe(true);
  });

  it('ends at the first day with data', async () => {
    // A Saturday.
    server.extent = { first_day: '2026-12-05', last_day: '2026-12-24' };
    await open('/sites/1/history/week/2026-12-08');
    await press('前の週');
    expect(address()).toBe('/sites/1/history/week/2026-12-05');
    expect(isOff('前の週')).toBe(true);
    await press('日');
    expect([title(), isOff('前の日')]).toEqual(['2026年12月5日（土）', true]);
  });

  it('returns to the present without a date in the address', async () => {
    await open('/sites/1/history/week/2026-12-06');
    await press('今週');
    expect(address()).toBe('/sites/1/history/week');
    await press('日');
    expect(address()).toBe('/sites/1/history');
  });

  it('goes to a day that is pressed in the calendar', async () => {
    await open('/sites/1/history/day/2026-12-20');
    await press(/日付を選ぶ/);
    expect(document.activeElement).toBe(button('2026年12月20日（日）'));
    chooseIn('年', withUnit(2025, '年'));
    chooseIn('月', withUnit(3, '月'));
    await press('2025年3月4日（火）');
    expect(address()).toBe('/sites/1/history/day/2025-03-04');
    expect(document.querySelector('dialog[open]')).toBeNull();
    // What is only looked at is forgotten.
    await press(/日付を選ぶ/);
    await press('次の月');
    await press('閉じる');
    await press(/日付を選ぶ/);
    expect(control('月').textContent).toBe(withUnit(3, '月'));
  });

  it('goes to a day in the field of a phone, once that is confirmed', async () => {
    beOnPhone();
    await open('/sites/1/history/day/2026-12-20');
    await press(/日付を選ぶ/);
    const input = dateField();
    expect([input.value, input.min, input.max]).toEqual(['2026-12-20', '2021-12-25', '2026-12-24']);
    fireEvent.change(input, { target: { value: '2025-03-04' } });
    expect(address()).toBe('/sites/1/history/day/2026-12-20');
    await press('表示');
    expect(address()).toBe('/sites/1/history/day/2025-03-04');
    expect(document.querySelector('dialog[open]')).toBeNull();
  });
});

describe('the present day', () => {
  it('is that of the home by the clock of the server', async () => {
    server.users.alice = { password: '', sites: [{ ...HOME, timezone: 'Pacific/Auckland' }] };
    server.offset = 13;
    // There, it is already 1:00 of the next day. The browser is a week behind.
    server.now = () => Date.now() + 9 * 60 * MINUTE + 7 * DAY;
    vi.setSystemTime(NOON - 7 * DAY);
    await open();
    expect(title()).toBe('2026年12月25日（金）');
  });

  it('is found by asking if the browser does not know the time zone', async () => {
    vi.setSystemTime(Date.parse('2026-12-23T18:00:00Z'));
    server.users.alice = { password: '', sites: [{ ...HOME, timezone: 'Mars/Olympus' }] };
    await open();
    expect(title()).toBe('2026年12月24日（木）');
    expect(server.periods).toContain('power 2026-12-24 2026-12-25');
    expect(server.periods).not.toContain('power 2026-12-23 2026-12-24');
  });

  it('changes at midnight without a date in the address, and only then', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:58:40Z'));
    await open();
    await pass(2 * MINUTE);
    expect(title()).toBe('2026年12月25日（金）');
    expect(server.periods).toContain('power 2026-12-25 2026-12-26');
    expect(isOff('次の日')).toBe(true);
  });

  it('stays the day that was chosen, and gets its last minutes after midnight', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:58:40Z'));
    await open('/sites/1/history/day/2026-12-24');
    await pass(2 * MINUTE);
    expect(title()).toBe('2026年12月24日（木）');
    expect(isOff('次の日')).toBe(false);
    await pass(3 * MINUTE);
    const count = server.periods.length;
    await pass(10 * MINUTE);
    expect(server.periods).toHaveLength(count);
    expect(server.periods.filter((period) => period.startsWith('power'))).toHaveLength(5);
  });

  it('says up to when the totals are, and which row is not complete', async () => {
    server.energy = { ...KNOWN, energy_until: '2026-12-24T02:59:00Z' };
    server.items = (start) => ({
      energy_until: new Date(Date.parse(start) + 59 * MINUTE).toISOString(),
    });
    await open();
    expect(totals()).toContain('11:59まで');
    expect(rows().at(-1)?.[0]).toBe('12時途中');
    expect(rows().at(-2)?.[0]).toBe('11時');
    expect(totals()).not.toContain('＊');
    expect(screen.getByText('今').style.left).toBe('calc(50% + 0.5625rem)');
    await press('前の日');
    expect(totals()).not.toContain('まで');
    expect(screen.queryByText('今')).toBeNull();
    await press('今日');
    await press('週');
    expect(totals()).toContain('12月24日（木） 11:59まで');
  });
});

describe('what is shown', () => {
  it('has the totals and both shares', async () => {
    await open();
    expect(totals()).toContain('自給率 75%自家消費率 75%'.replace(' 自家', '自家'));
    expect(totals()).toContain(
      '発電12.3 kWh消費10.0 kWh買電2.5 kWh売電3.1 kWh充電4.0 kWh放電3.5 kWh',
    );
    expect(totals()).not.toContain('＊');
    expect(totals()).not.toContain('一部欠測');
  });

  it('has shares that are nearly all or nearly nothing', async () => {
    server.energy = { ...KNOWN, house_wh: 20_000, bought_wh: 80, pv_wh: 20_000, sold_wh: 19_900 };
    await open();
    expect(totals()).toContain('自給率 99%以上自家消費率 1%未満');
  });

  it('has four charts with the same time axis and one position for all of them', async () => {
    await open();
    expect(drawn).toHaveLength(4);
    expect(drawn.map(({ series }) => series.map(({ color, values }) => [color, values]))).toEqual([
      [
        ['--solar', [0, 1.5, null, 2]],
        ['--house', [0.5, 0.4, null, 0]],
      ],
      [['--grid', [0.5, -1, null, 2.5]]],
      [['--battery', [0, 0.8, null, -1.5]]],
      [['--battery', [40, 41, null, 42]]],
    ]);
    expect(drawn.map(({ scale }) => [scale.min ?? 0, scale.max])).toEqual([
      [0, 2],
      [-1, 3],
      [-1.5, 1],
      [0, 100],
    ]);
    expect(new Set(drawn.map(({ ticks }) => ticks)).size).toBe(1);
    expect(drawn.map(({ hasHours }) => hasHours)).toEqual([false, false, false, true]);
    expect(value()).toBe('0:03、発電 2.00 kW、消費 0.00 kW、買電 2.50 kW、放電 1.50 kW、残量 42%');
    expect(course()).not.toContain('平均');
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'End' });
    const dots = [...document.querySelectorAll<HTMLElement>('[style*="background"]')];
    // How far down in the plot, in percent.
    expect(dots.map(({ style }) => Number(/([\d.]+)%/.exec(style.top)?.[1] ?? 0))).toEqual([
      0,
      100,
      // 2.5 kW above 0, of 3 above and 1 below it.
      (100 * 0.5) / 4,
      100,
      58,
    ]);
    // What was discharged has a colour of its own, unlike what was bought.
    expect(dots.map(({ style }) => style.background)).toEqual(
      ['solar', 'house', 'grid', 'discharged', 'battery'].map((name) => `var(--${name})`),
    );
    // Moving over them does not draw them again.
    expect(drawn).toHaveLength(4);
  });

  it('says how coarse old values are, and to which time they belong', async () => {
    server.power = { ...POWER, step_s: 3600 };
    await open('/sites/1/history/day/2022-05-05');
    expect(course()).toContain('1時間ごとの平均');
    expect(drawn.map(({ series }) => series[0]?.meaning)).toEqual([
      'average',
      'average',
      'average',
      'end',
    ]);
    expect(value()).toContain('3:00～4:00、発電');
  });

  it('says which side of the line is which', async () => {
    server.power = { ...POWER, grid_power_w: [-500, 1000], battery_power_w: [-800, 800] };
    server.power = { ...server.power, pv_power_w: [0, 0], house_power_w: [0, 0] };
    await open();
    expect(course()).toMatch(/上が買電下が売電（kW）.*上が充電下が放電（kW）/);
    // What is above 0 in the charts, and what is below.
    expect(value()).toContain('売電 1.00 kW、充電 0.80 kW');
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    expect(value()).toContain('買電 0.50 kW、放電 0.80 kW');
  });

  it('has the days of a week, each of which leads to its own screen', async () => {
    server.power = { ...POWER, step_s: 900 };
    await open('/sites/1/history/week');
    expect(drawn[0]?.ticks.map(({ at }) => at / 1440)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    // The days are named below it. Where the hours would be, there is room for them.
    expect(drawn[3]?.hasHours && drawn[3].ticks.map(({ label }) => label).join('')).toBe('');
    expect(course()).toContain('15分ごとの平均');
    expect(value()).toContain('12月21日（月） 0:45～1:00、');
    const days = within(screen.getByRole('list', { name: 'この週の日' }));
    expect(days.getAllByRole('listitem').map(text)).toHaveLength(7);
    // Those to come have nothing to show.
    expect(days.getAllByRole('link')).toHaveLength(4);
    fireEvent.click(days.getByRole('link', { name: '12月22日（火）を表示' }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-12-22');
    // The link is gone, and with it the focus.
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
  });

  it('has a table by hour with the charge at the end of each', async () => {
    server.items = (start) =>
      start === '2026-12-22T16:00:00.000Z'
        ? { pv_wh: null, house_wh: -4, soc_last: null }
        : { soc_last: 55 };
    await open('/sites/1/history/day/2026-12-23');
    expect(rows()[0]).toEqual(['時刻', '発電', '消費', '買電', '売電', '充電', '放電', '残量']);
    expect(rows()).toHaveLength(25);
    expect(rows()[1]).toEqual(['0時', '12.3', '10.0', '2.5', '3.1', '4.0', '3.5', '55']);
    expect(rows()[2]).toEqual(['1時', '－', '0.0', '2.5', '3.1', '4.0', '3.5', '－']);
    expect(screen.getAllByRole('rowheader')).toHaveLength(24);
  });

  it('has a table by day with the charge at the last reading of each', async () => {
    const soc_percent = new Array(7 * 96).fill(null);
    soc_percent[0] = 11;
    soc_percent[95] = 12;
    soc_percent[96 + 40] = 13;
    server.power = { ...POWER, step_s: 900, soc_percent };
    await open('/sites/1/history/week/2026-12-14');
    expect(rows()).toHaveLength(8);
    expect(rows()[1]?.[0]).toBe('14（月）');
    expect(rows().map((row) => row.at(-1))).toEqual([
      '残量',
      '12',
      '13',
      ...new Array(5).fill('－'),
    ]);
    fireEvent.click(screen.getByRole('link', { name: '12月16日（水）' }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-12-16');
  });

  it('shows the charts or the table on a phone, and keeps that for other days', async () => {
    await open('/sites/1/history/day/2026-12-20');
    const view = () => document.querySelector('[data-view]')?.getAttribute('data-view');
    expect([view(), button('グラフ').getAttribute('aria-pressed')]).toEqual(['charts', 'true']);
    await press('表');
    await press('前の日');
    expect([view(), button('表').getAttribute('aria-pressed')]).toEqual(['table', 'true']);
  });

  it('marks what is special about the totals and the rows', async () => {
    server.summary = { is_partial: true };
    server.energy = { ...KNOWN, gap_from: '2026-12-20T14:10:00Z' };
    server.items = (start) => (start === '2026-12-20T15:00:00.000Z' ? {} : { gap_from: null });
    await open('/sites/1/history/day/2026-12-21');
    expect(totals()).toContain('合計＊');
    expect(totals()).toContain('一部欠測');
    expect(totals()).toContain('12月20日（日） 23:10からこの日の最初の測定までの分');
    expect(rows()[1]?.[0]).toBe('0時＊1');
    expect(rows()[2]?.[0]).toBe('1時');
    expect(screen.getByText('＊1 測定が途切れていた間の分も含まれています。')).toBeDefined();
  });
});

describe('longer periods', () => {
  const dates = () => screen.getByRole('list', { name: /の(日|月|年)$/ });
  /** The names below the bars, without the words that only some widths have. */
  const names = () => within(dates()).getAllByRole('listitem').map(text);
  /** What is written below the bars. */
  const remarks = () => {
    const last = dates().parentElement as HTMLElement;
    return [...last.querySelectorAll(':scope > ol ~ p')].map(text);
  };
  const NOTHING: Partial<EnergyItem> = {
    pv_wh: null,
    house_wh: null,
    bought_wh: null,
    sold_wh: null,
    charged_wh: null,
    discharged_wh: null,
    has_data: false,
    samples: 0,
  };
  /** Up to when all of it is over. */
  const month = '/sites/1/history/month/2026-02-10';

  it.each([
    ['month', '2026年12月', 'day', '2026-12-01 2027-01-01'],
    ['year', '2026年', 'month', '2026-01-01 2027-01-01'],
    ['all', '2021年12月25日（土）～今日', 'year', '2000-01-01 2100-01-01'],
  ])('ask for the energy, but not for the power: %s', async (kind, name, unit, limits) => {
    await open(`/sites/1/history/${kind}`);
    expect(server.periods.sort()).toEqual([
      `energy ${limits} ${unit}`,
      // Of all of the time, there would be marks nearly everywhere.
      ...(kind === 'all' ? [] : [`periods ${limits}`]),
      `summary ${limits}`,
    ]);
    expect(document.title).toBe(`${name} 自宅の履歴 - ひだまり`);
    expect(drawn).toHaveLength(0);
    expect(bars).toHaveLength(3);
    expect(totals()).toContain('発電12.3 kWh');
  });

  it('keep the chosen day from one kind to the next and back', async () => {
    await open('/sites/1/history/day/2024-02-29');
    for (const [kind, name] of [
      ['月', '2024年2月'],
      ['年', '2024年'],
    ] as const) {
      await press(kind);
      expect(title()).toBe(name);
    }
    await press('全期間');
    expect(address()).toBe('/sites/1/history/all/2024-02-29');
    await press('日');
    expect(title()).toBe('2024年2月29日（木）');
  });

  it('move by one, and return to the present one', async () => {
    await open('/sites/1/history/month/2026-03-31');
    await press('前の月');
    expect(address()).toBe('/sites/1/history/month/2026-02-28');
    await press('今月');
    expect(address()).toBe('/sites/1/history/month');
    expect([isOff('今月'), isOff('次の月')]).toEqual([true, true]);
    await press('年');
    expect([isOff('今年'), isOff('次の年')]).toEqual([true, true]);
    await press('前の年');
    expect(title()).toBe('2025年');
  });

  it('have nothing to move or to choose if that is all of the time', async () => {
    await open('/sites/1/history/all');
    const bar = button('日').parentElement?.parentElement as HTMLElement;
    // One keeps the room, and is hidden by the style sheet.
    const others = within(bar).getAllByRole('button').slice(5);
    expect(others.map(text)).toEqual(['今日', 'グラフ', '表']);
    expect(others.map((other) => other.hasAttribute('data-none'))).toEqual([true, false, false]);
    expect(bar.textContent).toContain('2021年12月25日（土）～今日');
  });

  describe('chosen directly', () => {
    const numberIn = ({ textContent }: HTMLElement) => Number.parseInt(textContent, 10);
    const chosen = (name: string) => numberIn(control(name));
    const options = (name: string) => {
      const numbers = optionsOf(name).map(numberIn);
      fireEvent.keyDown(control(name), { key: 'Escape' });
      return numbers;
    };
    const choose = (name: string, value: number) => chooseIn(name, withUnit(value, name));

    it('are a month of a year, within the limits', async () => {
      await open('/sites/1/history/month/2026-03-31');
      await press(/月を選ぶ/);
      expect([chosen('年'), chosen('月')]).toEqual([2026, 3]);
      expect(options('年')).toEqual([2026, 2025, 2024, 2023, 2022, 2021]);
      expect(options('月')).toHaveLength(12);
      // There, only one has data.
      choose('年', 2021);
      expect([options('月'), chosen('月')]).toEqual([[12], 12]);
      choose('年', 2024);
      choose('月', 2);
      expect(address()).toBe('/sites/1/history/month/2026-03-31');
      await press('表示');
      expect(address()).toBe('/sites/1/history/month/2024-02-29');
      expect(document.querySelector('dialog[open]')).toBeNull();
    });

    it('are not to come yet', async () => {
      vi.setSystemTime(Date.parse('2026-05-10T03:00:00Z'));
      await open('/sites/1/history/month/2025-11-10');
      await press(/月を選ぶ/);
      choose('年', 2026);
      expect(options('月')).toEqual([1, 2, 3, 4, 5]);
      expect(chosen('月')).toBe(5);
      await press('表示');
      expect(address()).toBe('/sites/1/history/month/2026-05-10');
    });

    it('begin with what is shown each time', async () => {
      await open('/sites/1/history/month/2026-03-31');
      await press(/月を選ぶ/);
      choose('月', 7);
      await press('前の月');
      await press(/月を選ぶ/);
      expect(chosen('月')).toBe(2);
    });

    it('are a year', async () => {
      await open('/sites/1/history/year/2026-03-31');
      await press(/年を選ぶ/);
      expect(screen.queryByRole('combobox', { name: '月' })).toBeNull();
      choose('年', 2023);
      await press('表示');
      expect(address()).toBe('/sites/1/history/year/2023-03-31');
    });
  });

  it.each([
    ['2026-02-10', 28],
    ['2024-02-10', 29],
    ['2026-04-10', 30],
    ['2026-03-10', 31],
  ])('have a bar and a row for each day of the month: %s', async (date, count) => {
    await open(`/sites/1/history/month/${date}`);
    expect(bars.map((chart) => chart.count)).toEqual([count, count, count]);
    expect(bars[0]?.series[0]?.values).toHaveLength(count);
    expect(rows()).toHaveLength(count + 1);
    expect(within(dates()).getAllByRole('link')).toHaveLength(count);
  });

  it('have what belongs together in each chart, on the same axis', async () => {
    server.energy = { ...KNOWN, house_wh: -4 };
    await open(month);
    const series = bars.map(({ series }) =>
      series.map(({ color, side, values }) => [color, side, values[0]]),
    );
    expect(series).toEqual([
      [
        ['--solar', undefined, 12.34],
        ['--house', undefined, 0],
      ],
      [
        ['--grid', 'up', 2.5],
        ['--sold', 'down', 3.085],
      ],
      [
        ['--battery', 'up', 4],
        ['--discharged', 'down', 3.5],
      ],
    ]);
    expect(bars.map(({ scale }) => [scale.min ?? 0, scale.max])).toEqual([
      [0, 15],
      [-4, 4],
      [-4, 4],
    ]);
    // Each Monday, as weeks begin with it.
    expect(bars[0]?.lines).toEqual([1, 8, 15, 22]);
    expect(value()).toBe(
      '2月28日（土）、発電 12.3 kWh、消費 0.0 kWh、買電 2.5 kWh、売電 3.1 kWh、充電 4.0 kWh、放電 3.5 kWh',
    );
  });

  it('describe the bars for those who cannot see them', async () => {
    server.items = (start) =>
      ({
        '2026-02-02T15:00:00.000Z': NOTHING,
        '2026-02-04T15:00:00.000Z': { pv_wh: 20_000 },
      })[start] ?? {};
    await open(month);
    expect(course()).toContain('2月1日（日）から2月28日（土）までの、1日ごとの電力量。');
    expect(course()).toContain('発電は最大20.0 kWh（2月5日（木））。');
    expect(course()).toContain('測定値がない日があります（3日）。');
  });

  it('have the table of the same days, months and years, without the charge', async () => {
    await open(month);
    expect(rows()[0]).toEqual(['日', '発電', '消費', '買電', '売電', '充電', '放電']);
    expect(rows()[1]).toEqual(['1（日）', '12.3', '10.0', '2.5', '3.1', '4.0', '3.5']);
    expect(section('1日ごとの電力量')).not.toContain('残量');
    await press('年');
    expect(rows().map(([name]) => name)).toEqual([
      '月',
      ...Array.from({ length: 12 }, (_, index) => `${index + 1}月${index === 11 ? '途中' : ''}`),
    ]);
    expect(section('1か月ごとの電力量')).toContain('単位はkWh。');
  });

  it('begin with the first year that has data', async () => {
    server.items = (start) =>
      start < '2020-12-31' ? NOTHING : { samples: 1000, pv_wh: Number(start.slice(0, 4)) * 1000 };
    await open('/sites/1/history/all');
    expect(rows().map(([name]) => name)).toEqual([
      ...['年', '2021年＊1', '2022年', '2023年', '2024年', '2025年', '2026年途中'],
    ]);
    expect(bars[0]?.count).toBe(6);
    // Each under its own year. In Japan, one begins at the end of the year before in UTC.
    expect(bars[0]?.series[0]?.values).toEqual([2020, 2021, 2022, 2023, 2024, 2025]);
    // Below the bars, and so to the right of the numbers beside them.
    const { style } = within(dates()).getAllByRole('listitem')[3] as HTMLElement;
    expect(style.left).toBe('calc(50% + 0.875rem)');
    expect(bars[0]?.left).toBe(WIDE_LEFT);
    expect(names()).toEqual(['＊2021年', '2022年', '2023年', '2024年', '2025年', '途中2026年']);
    expect(remarks()[0]).toContain('＊2021年：途中から測定を始めた');
    // It has no other beginning than that, so there is nothing to say of the totals.
    expect(totals()).not.toContain('＊');
  });

  it('lead to what is behind a label, a row and a bar', async () => {
    await open('/sites/1/history/all/2026-08-31');
    fireEvent.click(within(dates()).getByRole('link', { name: '2024年を表示' }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/year/2024-08-31');
    fireEvent.click(screen.getByRole('link', { name: '2024年2月' }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/month/2024-02-29');
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Enter' });
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2024-02-01');
    // What had the focus is gone.
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
  });

  it('have a link beside the values that a finger has left there', async () => {
    await open(month);
    const slider = screen.getByRole('slider');
    const width = 28 * 10 + (PLOT.left + PLOT.right) * 16;
    vi.spyOn(slider, 'getBoundingClientRect').mockReturnValue({ left: 0, width } as DOMRect);
    const finger = { pointerType: 'touch', isPrimary: true, clientX: PLOT.left * 16 + 125 };
    // The mouse has the bar itself for that.
    fireEvent.pointerMove(slider, { ...finger, pointerType: 'mouse' });
    expect(screen.queryByText('この日を表示')).toBeNull();
    fireEvent.pointerDown(slider, finger);
    fireEvent.pointerUp(slider, finger);
    fireEvent.click(screen.getByText('この日を表示'));
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-02-13');
  });

  it('forget what a finger has left there in the period before', async () => {
    await open('/sites/1/history/year/2026-09-10');
    const slider = screen.getByRole('slider');
    const width = 12 * 20 + (WIDE_LEFT + PLOT.right) * 16;
    vi.spyOn(slider, 'getBoundingClientRect').mockReturnValue({ left: 0, width } as DOMRect);
    const finger = { pointerType: 'touch', isPrimary: true, clientX: WIDE_LEFT * 16 + 170 };
    fireEvent.pointerDown(slider, finger);
    fireEvent.pointerUp(slider, finger);
    fireEvent.click(screen.getByText('この月を表示'));
    await pass(0);
    expect(address()).toBe('/sites/1/history/month/2026-09-10');
    expect(screen.queryByText('この日を表示')).toBeNull();
    expect(document.querySelector('[data-side=left], [data-side=right]')).toBeNull();
    // The canvases are still the same.
    expect(screen.getByRole('slider')).toBe(slider);
    act(() => navigate(-1));
    await pass(0);
    expect(title()).toBe('2026年');
    expect(screen.queryByText('この月を表示')).toBeNull();
    // From one year to the next as well.
    fireEvent.pointerDown(slider, finger);
    fireEvent.pointerUp(slider, finger);
    expect(screen.getByText('この月を表示')).toBeDefined();
    await press('前の年');
    expect(title()).toBe('2025年');
    expect(screen.queryByText('この月を表示')).toBeNull();
  });

  describe('with a gap of some days', () => {
    /** Midnight of a day of February in Japan. */
    const at = (day: number) =>
      new Date(Date.parse('2026-01-31T15:00:00Z') + (day - 1) * DAY).toISOString();
    const HIGH = {
      ...{ pv_wh: 68_050, house_wh: 9_000, sold_wh: 1_000, bought_wh: 20_000 },
      gap_from: at(4),
    };
    const numbers = () =>
      [...document.querySelectorAll('[class*=_number_][style]')].map((number) => [
        text(number),
        number.parentElement?.dataset.side,
      ]);
    const scales = () => bars.map(({ scale: { min = 0, max } }) => [min, max]);

    it('cut off the bar that has all of it, and write its value', async () => {
      server.items = (start) => ({ [at(4)]: NOTHING, [at(5)]: HIGH })[start] ?? {};
      await open(month);
      // As without that day.
      expect(scales()).toEqual([
        [0, 15],
        [-4, 4],
        [-4, 4],
      ]);
      expect(numbers()).toEqual([
        ['68.1', 'up'],
        ['20.0', 'up'],
      ]);
      // They have room in the charts, but only where there are any.
      expect(bars.map(({ top, bottom }) => [top, bottom])).toEqual([
        [1.25, 0.5],
        [1.25, 0.5],
        [0.5, 0.5],
      ]);
      expect(rows()[5]?.slice(1, 5)).toEqual(['68.1', '9.0', '20.0', '1.0']);
      expect(bars[0]?.series[0]?.values[4]).toBe(68.05);
    });

    it('cut off nothing that fits', async () => {
      server.items = (start) =>
        ({ [at(4)]: NOTHING, [at(5)]: { gap_from: at(4), pv_wh: 14_900 } })[start] ?? {};
      await open(month);
      expect(scales()[0]).toEqual([0, 15]);
      expect(numbers()).toEqual([]);
    });

    it.each([
      // The others need an axis up to 15.
      [22_500, 30, []],
      [22_600, 15, [['22.6', 'up']]],
    ])('cut off only what is clearly higher: %i Wh', async (pv_wh, max, cut) => {
      server.items = (start) =>
        ({ [at(4)]: NOTHING, [at(5)]: { gap_from: at(4), pv_wh } })[start] ?? {};
      await open(month);
      expect(scales()[0]).toEqual([0, max]);
      expect(numbers()).toEqual(cut);
    });

    it('have a scale for them if there is nothing else', async () => {
      server.items = () => ({ ...HIGH, gap_from: '2025-12-01T00:00:00Z' });
      await open(month);
      expect(scales()[0]).toEqual([0, 80]);
      expect(numbers()).toEqual([]);
    });

    it('do not measure them by a day that has only begun', async () => {
      vi.setSystemTime(Date.parse('2026-02-01T15:10:00Z'));
      server.items = (start) =>
        start === at(2)
          ? { pv_wh: 0, house_wh: 10, sold_wh: 0, bought_wh: 10 }
          : { ...HIGH, gap_from: '2026-01-20T00:00:00Z' };
      await open('/sites/1/history/month');
      expect(scales()[0]).toEqual([0, 80]);
      expect(numbers()).toEqual([]);
    });

    it('do not call that the most of a day', async () => {
      server.items = (start) =>
        ({ [at(4)]: NOTHING, [at(5)]: HIGH, [at(9)]: { pv_wh: 13_000 } })[start] ?? {};
      server.energy = { ...KNOWN, sold_wh: 40, charged_wh: 0 };
      await open(month);
      expect(course()).toContain('発電は最大13.0 kWh（2月9日（月））。');
      expect(course()).toContain(
        '測定が途切れていた間の分を含む日（5日）は、最大の計算から除いています。',
      );
      expect(course()).toContain('充電はありませんでした。');
      // There was some in the gap, so that is neither nothing nor the most of a day.
      expect(course()).not.toContain('売電はありませんでした');
      expect(course()).not.toContain('売電は最大');
    });
  });

  it('name the day on which something happened beside the totals, and only there', async () => {
    server.energy = { ...KNOWN, device_replaced: true };
    server.items = (start) => ({
      device_replaced: ['2026-02-04', '2026-02-11'].includes(start.slice(0, 10)),
      // Something else, on another day.
      implausible: start.startsWith('2026-02-20') ? 1 : 0,
    });
    await open(month);
    expect(totals()).toContain('5日、12日に機器を交換したため、前の機器の');
    expect(remarks()).toEqual([]);
    expect(course()).not.toContain('機器を交換したため');
    cleanup();
    server.energy = { ...KNOWN, implausible: 9 };
    server.items = (start) => ({ implausible: Number(start.slice(8, 10)) % 5 === 0 ? 1 : 0 });
    await open(month);
    expect(totals()).toContain('6日、11日、16日などに正しく読み取れなかった値があるため、');
    cleanup();
    // Without the rows, it is still true.
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await open(month);
    expect(totals()).toContain('正しく読み取れなかった値があるため、');
  });

  it('say of which amount nothing is known if that is only one', async () => {
    server.items = (start) =>
      start === '2026-02-04T15:00:00.000Z' ? { sold_wh: null, house_wh: null } : {};
    await open(month);
    expect(remarks()).toEqual(['5日：消費、売電の値がありません。']);
    expect(document.querySelectorAll('[class*=plot] > [class*=missing]')).toHaveLength(2);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    for (let i = 0; i < 4; i++)
      fireEvent.keyDown(screen.getByRole('slider'), { key: 'ArrowRight' });
    expect(value()).toContain('買電 2.5 kWh、売電 －、');
  });

  it('have only one stop for the keyboard, and all days for screen readers', async () => {
    await open(month);
    const links = within(dates()).getAllByRole('link');
    expect(links).toHaveLength(28);
    expect(links.every((link) => link.tabIndex === -1)).toBe(true);
    expect(screen.getByRole('slider').tabIndex).toBe(0);
  });

  it('say how the keyboard and fingers use them, and go by a week, a quarter or five years', async () => {
    for (const [kind, it, back] of [
      ['month/2026-02-28', '日', '2月21日'],
      ['year/2025-02-28', '月', '2025年9月'],
      ['all', '年', '2021年'],
    ] as const) {
      await open(`/sites/1/history/${kind}`);
      expect(course()).toContain(`押すと、値とその${it}へのリンクを表示`);
      fireEvent.keyDown(screen.getByRole('slider'), { key: 'PageDown' });
      expect(value()).toContain(back);
      cleanup();
    }
  });

  it('leave out some names where there is little room', async () => {
    const levels = () =>
      within(dates())
        .getAllByRole('listitem')
        .map(({ dataset }) => Number(dataset.level));
    await open(month);
    // Mondays stay.
    expect(levels().slice(0, 9)).toEqual([2, 0, 2, 2, 2, 2, 2, 2, 0]);
    await press('年');
    expect(levels().slice(0, 4)).toEqual([0, 1, 1, 0]);
    for (const [first, expected] of [
      [2024, [0, 0, 0]],
      [2021, [1, 0, 1, 0, 1, 0]],
      [2017, [2, 0, 2, 1, 2, 0, 2, 1, 2, 0]],
    ] as const) {
      cleanup();
      server.items = (start) => (start < `${first - 1}-12-31` ? NOTHING : {});
      await open('/sites/1/history/all');
      expect(levels()).toEqual(expected);
    }
  });

  it('make room for long numbers from 1000 kWh on', async () => {
    const isLong = () =>
      [...document.querySelectorAll('table')].map((e) => e.hasAttribute('data-long'));
    await open(month);
    expect(isLong()).toEqual([false]);
    cleanup();
    server.energy = { ...KNOWN, pv_wh: 1_000_000 };
    await open(month);
    expect(isLong()).toEqual([true]);
  });

  it('tell what is not known from what was nothing, and mark what lacks something', async () => {
    const at = (day: number, hours = 0) =>
      new Date(
        Date.parse('2026-01-31T15:00:00Z') + (day - 1) * DAY + hours * 60 * MINUTE,
      ).toISOString();
    server.items = (start) =>
      ({
        [at(4)]: { energy_until: at(4, 5), samples: 300 },
        [at(5)]: NOTHING,
        [at(6)]: NOTHING,
        [at(7)]: { gap_from: at(4, 5), samples: 600 },
        [at(12)]: { device_replaced: true },
        [at(20)]: { pv_wh: 0 },
      })[start] ?? {};
    await open(month);
    expect(bars[0]?.series[0]?.values.slice(3, 7)).toEqual([12.34, null, null, 12.34]);
    expect(bars[0]?.series[0]?.values[19]).toBe(0);
    expect(document.querySelectorAll('[class*=plot] > [class*=missing]')).toHaveLength(3);
    expect(names().filter((name) => name.startsWith('＊'))).toHaveLength(3);
    // One sentence for the gap. What the totals say as well, is only there.
    expect(remarks()).toEqual([
      '4日の途中から7日の途中まで測定が途切れました。その間の分は7日の分に含まれています。',
    ]);
    // The same as in the table.
    expect(rows().flatMap(([name]) => (name?.includes('＊') ? name : []))).toEqual([
      ...['4（水）＊1', '7（土）＊2', '12（木）＊3'],
    ]);
    const slider = screen.getByRole('slider');
    fireEvent.keyDown(slider, { key: 'Home' });
    for (let i = 0; i < 4; i++) fireEvent.keyDown(slider, { key: 'ArrowRight' });
    expect(value()).toBe('2月5日（木）、測定値がありません。');
    fireEvent.keyDown(slider, { key: 'ArrowLeft' });
    expect(value()).toContain('放電 3.5 kWh、＊測定が途切れたため、その後の分は含まれていません。');
  });

  describe('that are not over', () => {
    it('say up to when, and have room for what is to come', async () => {
      await open('/sites/1/history/month');
      expect(totals()).toContain('12月24日（木） 12:00まで');
      expect(rows()).toHaveLength(25);
      expect(rows().at(-1)?.[0]).toBe('24（木）途中');
      expect([bars[0]?.count, bars[0]?.series[0]?.values.length]).toEqual([31, 24]);
      expect(names()).toHaveLength(31);
      expect(within(dates()).getAllByRole('link')).toHaveLength(24);
      expect(value()).toContain('12月24日（木）（途中）、');
      expect(screen.getByText('今')).toBeDefined();
      await press('前の月');
      expect(screen.queryByText('今')).toBeNull();
      expect(value()).not.toContain('途中');
    });

    it('have no line for the present if nothing comes after it on the axis', async () => {
      await open('/sites/1/history/year');
      expect(names().at(-1)).toBe('途中12月');
      expect(bars[0]?.lines).toEqual([]);
      expect(screen.queryByText('今')).toBeNull();
    });

    it('go on each minute, and draw only what is new', async () => {
      await open('/sites/1/history/month');
      await pass(MINUTE);
      expect(server.periods).toHaveLength(6);
      expect(bars).toHaveLength(3);
      server.items = (start) => (start === '2026-12-23T15:00:00.000Z' ? { pv_wh: 14_000 } : {});
      await pass(MINUTE);
      // Of the three charts, only the first one shows it.
      expect(bars.at(-1)?.series[0]?.values.at(-1)).toBe(4);
      expect(bars.filter(({ series }) => series[0]?.values.at(-1) === 14)).toHaveLength(1);
      act(() => setVisibility('hidden'));
      await pass(5 * MINUTE);
      expect(server.periods).toHaveLength(9);
    });

    it('become the next one at midnight without a date in the address', async () => {
      vi.setSystemTime(Date.parse('2026-12-31T14:58:40Z'));
      await open('/sites/1/history/year');
      await pass(2 * MINUTE);
      expect(title()).toBe('2027年');
      expect(rows()).toHaveLength(2);
    });
  });

  it('are fetched once if they are over, but again as long as readings can still arrive', async () => {
    const count = async (path: string) => {
      server.periods.length = 0;
      await open(path);
      await pass(6 * MINUTE);
      await press('日');
      await press(path.includes('month') ? '月' : '年');
      cleanup();
      return server.periods.filter((period) => period.startsWith('energy') && !/hour/.test(period))
        .length;
    };
    // Three days after the end of the year, and long after that of the month.
    vi.setSystemTime(Date.parse('2027-01-03T03:00:00Z'));
    expect(await count('/sites/1/history/year/2026-05-05')).toBe(2);
    expect(await count(month)).toBe(1);
  });

  it('say on which day the readings began', async () => {
    // Nine hours into the 25th, which nobody can see in a day.
    server.summary = { expected_samples: 6 * 1440 + 15 * 60 };
    server.items = (start) =>
      start < '2021-12-24T15:00:00.000Z'
        ? NOTHING
        : start === '2021-12-24T15:00:00.000Z'
          ? { samples: 15 * 60 }
          : {};
    await open('/sites/1/history/month/2021-12-28');
    expect(totals()).toContain(
      '＊12月25日（土）に測定を始めたため、それより前の分は含まれていません。',
    );
    // Nothing is missing before, and so nothing is marked or read there.
    expect(remarks()).toEqual([]);
    expect(document.querySelectorAll('[class*=plot] > [class*=missing]')).toHaveLength(0);
    expect(names()[24]).toBe('＊25日土');
    expect(course()).toContain('12月25日（土）から12月31日（金）までの');
    expect(course()).not.toContain('測定値がない');
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    expect(value()).toContain('12月25日（土）、');
    // There is nothing behind the days before.
    expect(within(dates()).getAllByRole('link')).toHaveLength(7);
    expect(isOff('前の月')).toBe(true);
    await press('年');
    expect(isOff('前の年')).toBe(true);
  });

  it('are absent like days and weeks', async () => {
    server.energy = {};
    await open(month);
    expect(screen.getByText('この月の測定値はありません')).toBeDefined();
    await press('今月');
    expect(screen.getByText('今月の測定値はまだありません')).toBeDefined();
    await press('全期間');
    expect(screen.getByText('まだ記録がありません')).toBeDefined();
    cleanup();
    await open('/sites/1/history/year/2020-05-05');
    fireEvent.click(screen.getByRole('link', { name: '最初の記録を表示' }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/year/2021-12-25');
    cleanup();
    await open('/sites/1/history/month/2027-01-01');
    expect(screen.getByText('この月はまだ始まっていません')).toBeDefined();
  });

  it('say so if there are readings, but no energy', async () => {
    server.energy = { has_data: true, samples: 5 };
    await open(month);
    expect(course()).toContain('この月の電力量は分かりません。');
    expect(screen.queryByRole('slider')).toBeNull();
  });

  it('keep the bars of the one before as a picture while the next one is loading', async () => {
    await open(month);
    const slow = later();
    server.overrides.set('GET /api/v1/sites/1/energy', slow.wait);
    server.overrides.set('GET /api/v1/sites/1/summary', later().wait);
    act(() => button('前の月').click());
    await pass(HOLD_MS / 2);
    expect(title()).toBe('2026年2月');
    await pass(HOLD_MS);
    expect(title()).toBe('2026年1月');
    expect(totals()).toContain('発電－');
    expect(document.querySelector('[inert] [role=slider]')).not.toBeNull();
    // It still has the days of its own month.
    expect(bars.at(-1)?.count).toBe(28);
    act(() => button('年').click());
    await pass(HOLD_MS + 50);
    expect(document.querySelector('[role=slider]')).toBeNull();
  });

  it('do not wait for the power, and say so if the bars cannot be fetched', async () => {
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    server.overrides.set('GET /api/v1/sites/1/power', () => failure(500, 'internal'));
    await open(month);
    expect(course()).toContain('推移を取得できません');
    expect(section('1日ごとの電力量')).toContain('表を取得できません');
    expect(totals()).toContain('発電12.3 kWh');
    server.overrides.clear();
    await pass(MINUTE);
    expect(rows()).toHaveLength(29);
    expect(bars).toHaveLength(3);
    // The bars of another month must not take the place of the message.
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await press('前の月');
    expect(course()).toContain('推移を取得できません');
    expect(document.querySelector('[role=slider]')).toBeNull();
  });
});

describe('zooming', () => {
  const back = () => screen.queryByRole('button', { name: '元に戻す' });
  /** What the charts show now: all of them the same. */
  const visible = () => {
    const last = drawn.slice(-4);
    expect(new Set(last.map(({ view }) => view)).size).toBe(1);
    const { from = 0, to = 0 } = last[0]?.view ?? {};
    return [from, to];
  };
  const said = () => screen.getAllByRole('status').map(text);
  const bar = () => text(back()?.closest('p') as Element);
  /** jsdom does not know the style sheet that hides it. */
  const isZoomed = () => !back()?.closest('p')?.hasAttribute('data-hidden');
  const powers = () => server.periods.filter((period) => period.startsWith('power'));

  it('is for all charts at once, and leaves everything else as it is', async () => {
    await open('/sites/1/history/day/2026-12-20');
    expect([visible(), isZoomed()]).toEqual([[0, 1440], false]);
    const [before, table, count] = [totals(), rows(), server.periods.length];
    zoomTo(680 / 1440, 785 / 1440);
    await pass(0);
    expect([visible(), isZoomed(), bar()]).toEqual([[680, 785], true, '11:20～13:05元に戻す']);
    expect(drawn.at(-1)?.ticks.map(({ label }) => label)).toEqual([
      ...['11:30', '12:00', '12:30', '13:00'],
    ]);
    expect([totals(), rows()]).toEqual([before, table]);
    expect(before).toContain('この日の合計');
    expect(address()).toBe('/sites/1/history/day/2026-12-20');
    // A day has nothing finer than what is there already.
    expect(server.periods).toHaveLength(count);
  });

  it('is announced once when it has come to rest', async () => {
    await open('/sites/1/history/day/2026-12-20');
    zoomTo(0.25, 0.75);
    await pass(100);
    // Longer than it would take to say where it was before.
    for (let i = 0; i < 5; i++) {
      turnWheel(-4);
      await pass(150);
    }
    expect(said().join()).not.toContain('拡大');
    // Here it settles, and only then the time begins after which it is said.
    await pass(250);
    await pass(400);
    expect(said().join()).not.toContain('拡大');
    await pass(200);
    expect(said().filter((text) => text.includes('拡大'))).toEqual(['6:00～15:49を拡大']);
    fireEvent.click(back() as HTMLElement);
    await pass(600);
    expect(said()).toContain('全体を表示');
  });

  it('ends with its button, which gives the focus to the charts', async () => {
    await open('/sites/1/history/day/2026-12-20');
    zoomTo(0.25, 0.75);
    back()?.focus();
    fireEvent.click(back() as HTMLElement);
    await pass(0);
    expect([visible(), isZoomed()]).toEqual([[0, 1440], false]);
    expect(document.activeElement).toBe(screen.getByRole('slider'));
  });

  it.each(['Escape', '0', 'the wheel'])(
    'gives the focus to the charts after %s as well',
    async (by) => {
      await open('/sites/1/history/day/2026-12-20');
      zoomTo(0.25, 0.75);
      back()?.focus();
      if (by === '0') fireEvent.keyDown(screen.getByRole('slider'), { key: by });
      else if (by === 'Escape') fireEvent.keyDown(back() as HTMLElement, { key: by });
      else for (let i = 0; i < 3; i++) turnWheel(50);
      await pass(300);
      expect(isZoomed()).toBe(false);
      expect(document.activeElement).toBe(screen.getByRole('slider'));
    },
  );

  it('does not take the focus from anything else', async () => {
    await open('/sites/1/history/day/2026-12-20');
    zoomTo(0.25, 0.75);
    button('前の日').focus();
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(isZoomed()).toBe(false);
    expect(document.activeElement).toBe(button('前の日'));
  });

  it('says from which to which time up to the end of the day', async () => {
    await open('/sites/1/history/day/2026-12-20');
    zoomTo(0.75, 1);
    expect(bar()).toContain('18:00～24:00');
  });

  it('fits the scales to what is visible, once that rests', async () => {
    const pv_power_w = new Array(1440).fill(500);
    pv_power_w[1000] = 5000;
    const grid_power_w = new Array(1440).fill(-200);
    grid_power_w[1000] = -5000;
    server.power = { ...POWER, pv_power_w, grid_power_w };
    await open('/sites/1/history/day/2026-12-20');
    // One of which nothing has changed is not drawn again.
    const scales = () => {
      const last = new Map(
        drawn.map((lines) => [`${lines.series[0]?.color}${lines.hasHours}`, lines]),
      );
      return [...last.values()].map(({ scale }) => [scale.min ?? 0, scale.max]);
    };
    expect(scales()).toEqual([
      [0, 6],
      [-2, 6],
      [-1.5, 1],
      [0, 100],
    ]);
    zoomTo(0.25, 0.5);
    const calm = [
      [0, 1],
      [-0.5, 0.5],
      [-0.5, 0.5],
      [0, 100],
    ];
    expect(scales()).toEqual(calm);
    // Around the left edge, from 6:00 to about 15:53 and further.
    turnWheel(50);
    turnWheel(50);
    expect(visible()[1]).toBeGreaterThan(1000);
    expect(scales()).toEqual(calm);
    await pass(300);
    expect(scales()[0]).toEqual([0, 6]);
  });

  it('shows all of a short charge from the grid only within an hour', async () => {
    /** 200 W from the battery, and from 1:00 on for a minute, 3 kW into it. */
    const curves = (watts: number) => {
      const [grid_power_w, battery_power_w] = [Array(1440).fill(0), Array(1440).fill(-200)];
      grid_power_w[60] = -watts - 200;
      battery_power_w[60] = watts;
      return { pv_power_w: Array(1440).fill(0), grid_power_w, battery_power_w };
    };
    server.power = { ...POWER, ...curves(3000) };
    const highest = () => drawn.slice(-4, -1).map(({ scale }) => scale.max);
    const written = () => [...document.querySelectorAll('[class*=_number_][style]')].map(text);
    await open('/sites/1/history/day/2026-12-20');
    expect(highest().slice(1)).toEqual([0.5, 0.5]);
    expect(written()).toEqual(['3.20', '3.00']);
    zoomTo(0, 0.1);
    expect(written()).toEqual(['3.20', '3.00']);
    fireEvent.keyDown(screen.getByRole('slider'), { key: '0' });
    zoomTo(0.03, 0.07);
    expect(highest().slice(1)).toEqual([4, 3]);
    expect(written()).toEqual([]);
    cleanup();
    // Beside another day, each by its own values.
    server.curves = (from) => curves(from < '2026-12-19T15' ? 2500 : 3000);
    await open('/sites/1/history/day/2026-12-20?compare=previous');
    expect(written()).toEqual(['3.202.70', '3.002.50']);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    for (let i = 0; i < 6; i++) {
      fireEvent.keyDown(screen.getByRole('slider'), { key: 'ArrowRight' });
    }
    expect(value()).toContain('買電 3.20 kW（前日 2.70 kW）、充電 3.00 kW（前日 2.50 kW）');
  });

  it('fits them to the parts of the lines that lead out of it, but not to averages beside it', async () => {
    const pv_power_w = new Array(1440).fill(500);
    pv_power_w[720] = 5000;
    server.power = { ...POWER, pv_power_w };
    await open('/sites/1/history/day/2026-12-20');
    const scale = () =>
      drawn.filter(({ series }) => series[0]?.color === '--solar').at(-1)?.scale.max;
    // The line to 12:00 is visible up to its end.
    zoomTo(0.25, 0.5);
    expect(scale()).toBe(6);
    server.power = {
      ...POWER,
      step_s: 3600,
      pv_power_w: pv_power_w.map((_, i) => (i === 12 ? 5000 : 500)),
    };
    await press('前の日');
    zoomTo(0.25, 0.5);
    expect(scale()).toBe(1);
  });

  it('has dots only on what is visible', async () => {
    server.power = { ...POWER, step_s: 3600 };
    for (const name of [
      'pv_power_w',
      'house_power_w',
      'grid_power_w',
      'battery_power_w',
    ] as const) {
      server.power[name] = new Array(24).fill(500);
    }
    server.power.soc_percent = new Array(24).fill(50);
    await open('/sites/1/history/day/2026-12-20');
    const dots = () => document.querySelectorAll('[style*="background"]').length;
    // From 6:42 to 13:42. The middle of the first hour is before it, but its end is not.
    zoomTo(402 / 1440, 822 / 1440);
    fireEvent.pointerMove(screen.getByRole('slider'), { pointerType: 'mouse', clientX: 40 });
    expect(value()).toContain('6:00～7:00');
    expect(dots()).toBe(1);
    // The end of the last one is after it.
    fireEvent.pointerMove(screen.getByRole('slider'), { pointerType: 'mouse', clientX: 1470 });
    expect(value()).toContain('13:00～14:00');
    expect(dots()).toBe(4);
  });

  it('ends with the period, and does not come back with it', async () => {
    await open('/sites/1/history/day/2026-12-20');
    zoomTo(0.25, 0.75);
    await press('前の日');
    expect([visible(), isZoomed()]).toEqual([[0, 1440], false]);
    await press('次の日');
    expect([visible(), isZoomed()]).toEqual([[0, 1440], false]);
    // A Monday, and the week that begins with it.
    await press('日');
    zoomTo(0.25, 0.75);
    await press('週');
    expect(visible()).toEqual([0, 7 * 1440]);
    zoomTo(0.25, 0.75);
    fireEvent.click(homeLink('実家'));
    await pass(0);
    expect(visible()).toEqual([0, 7 * 1440]);
  });

  it('stays when there is something new, also while a span is being marked', async () => {
    await open();
    zoomTo(0.25, 0.75);
    mark(0.25, 0.5);
    server.power = { ...POWER, pv_power_w: [...POWER.pv_power_w, 3000] };
    await pass(MINUTE);
    expect(drawn.at(-4)?.series[0]?.values.at(-1)).toBe(3);
    // It neither follows the present time, nor does it move at all.
    expect(visible()).toEqual([360, 1080]);
    release(0.5);
    expect(visible()).toEqual([540, 720]);
  });

  it('has a line at the present time only where that is', async () => {
    await open();
    zoomTo(0.25, 0.75);
    expect(screen.getByText('今').style.left).toBe('calc(50% + 0.5625rem)');
    zoomTo(0, 0.25);
    expect(screen.queryByText('今')).toBeNull();
  });

  describe('a week', () => {
    /** By the quarter of an hour, and by the minute for two days at most. */
    const answer = () => {
      const [, from = '', to = ''] = server.periods.at(-1)?.split(' ') ?? [];
      const minutes = (Date.parse(to) - Date.parse(from)) / MINUTE;
      const step = minutes > 2 * 1440 ? 15 : 1;
      const values = (value: number) => new Array(minutes / step).fill(value);
      return json(
        powerOf(
          from,
          {
            step_s: step * 60,
            pv_power_w: values(step === 1 ? 2000 : 1000),
            house_power_w: values(300),
            grid_power_w: values(0),
            battery_power_w: values(0),
            soc_percent: values(50),
          },
          9,
          to,
        ),
      );
    };
    const WEEK = '/sites/1/history/week/2026-12-07';
    /** Of the drawn values: how far they are apart, and at which day they begin. */
    const values = () => {
      const { stepMinutes, offset = 0, series } = drawn.at(-4) as Lines;
      return [stepMinutes, offset / 1440, series[0]?.values[0]];
    };
    beforeEach(() => {
      server.overrides.set('GET /api/v1/sites/1/power', answer);
    });

    it('gets each minute once no more than two days are visible', async () => {
      await open(WEEK);
      expect(values()).toEqual([15, 0, 1]);
      zoomTo(1.5 / 7, 3.5 / 7);
      await pass(0);
      // Two days long, but it is in three of them.
      expect(powers()).toEqual(['power 2026-12-07 2026-12-14']);
      expect(bar()).toContain('8日（火） 12:00～10日（木） 12:00');
      expect(drawn.at(-1)?.ticks.map(({ label }) => label)).toEqual([
        ...['12時', '0時', '12時', '0時', '12時'],
      ]);
      zoomTo(0.25, 0.75);
      await pass(0);
      expect(bar()).toContain('9日（水） 0:00～24:00');
      expect(powers().at(-1)).toBe('power 2026-12-09 2026-12-10');
      expect(values()).toEqual([1, 2, 2]);
      expect(visible()).toEqual([2 * 1440, 3 * 1440]);
      expect(course()).not.toContain('平均');
      expect(value()).toContain('12月9日（水） 23:59、発電 2.00 kW');
      // The totals, the table and the text for all of the week are not about that.
      expect(totals()).toContain('この週の合計');
      expect(course()).toContain('12月7日（月） 0:00～0:15から');
      fireEvent.click(back() as HTMLElement);
      expect(values()).toEqual([15, 0, 1]);
      expect(course()).toContain('15分ごとの平均');
    });

    it('has two days if the span is in both', async () => {
      await open(WEEK);
      zoomTo(1.5 / 7, 2.5 / 7);
      await pass(0);
      expect(powers().at(-1)).toBe('power 2026-12-08 2026-12-10');
      expect(values()).toEqual([1, 1, 2]);
    });

    it('does not ask again for a part of the days that are there', async () => {
      await open(WEEK);
      zoomTo(1.5 / 7, 2.5 / 7);
      await pass(0);
      const count = powers().length;
      zoomTo(0.6, 0.9);
      await pass(0);
      expect(bar()).toContain('9日（水） 2:24～9:36');
      expect(powers()).toHaveLength(count);
      expect(values()).toEqual([1, 1, 2]);
      // Others are not in it.
      fireEvent.click(back() as HTMLElement);
      zoomTo(4.2 / 7, 4.8 / 7);
      await pass(0);
      expect(powers().at(-1)).toBe('power 2026-12-11 2026-12-12');
      // From 0.6 of a day on the 11th to the same on the 8th.
      pushWheel(-5);
      await pass(300);
      expect(bar()).toContain('8日（火） 4:48～19:12');
      expect(powers().at(-1)).toBe('power 2026-12-08 2026-12-09');
    });

    it('keeps the averages until the minutes are there', async () => {
      await open(WEEK);
      const slow = later();
      server.overrides.set('GET /api/v1/sites/1/power', slow.wait);
      zoomTo(1.25 / 7, 1.5 / 7);
      await pass(1000);
      expect([values(), visible()]).toEqual([
        [15, 0, 1],
        [1.25 * 1440, 1.5 * 1440],
      ]);
      expect(course()).toContain('15分ごとの平均');
      expect(screen.queryByText('読み込んでいます…')).toBeNull();
      slow.answer(answer());
      await pass(0);
      expect(values()).toEqual([1, 1, 2]);
      expect(course()).not.toContain('平均');
    });

    it('keeps them as well if the minutes do not come, and tries again', async () => {
      await open(WEEK);
      server.overrides.set('GET /api/v1/sites/1/power', () => failure(500, 'internal'));
      zoomTo(1.25 / 7, 1.5 / 7);
      await pass(1000);
      expect(values()).toEqual([15, 0, 1]);
      expect(course()).toContain('15分ごとの平均');
      expect(course()).not.toContain('取得できません');
      server.overrides.set('GET /api/v1/sites/1/power', answer);
      await pass(MINUTE);
      expect(values()).toEqual([1, 1, 2]);
    });

    it('returns to them wherever the minutes are not enough', async () => {
      await open(WEEK);
      zoomTo(1.25 / 7, 1.5 / 7);
      await pass(0);
      const slow = later();
      server.overrides.set('GET /api/v1/sites/1/power', slow.wait);
      const scale = () =>
        drawn.filter(({ series }) => series[0]?.color === '--solar').at(-1)?.scale.max;
      expect(scale()).toBe(2);
      // Over the end of the day. The scale waits for the end of the movement.
      for (let i = 0; i < 4; i++) turnWheel(50);
      expect([values(), scale()]).toEqual([[15, 0, 1], 2]);
      await pass(300);
      expect(scale()).toBe(1);
      fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
      await pass(0);
      expect(visible()[0]).toBe(0);
      expect(values()).toEqual([15, 0, 1]);
      expect(value()).toContain('12月7日（月） 0:00～0:15');
    });

    it('goes on with the minutes of a day that is not over', async () => {
      await open('/sites/1/history/week');
      zoomTo(3.25 / 7, 3.5 / 7);
      await pass(0);
      const count = () => powers().filter((period) => period.includes('12-24 2026-12-25')).length;
      expect(count()).toBe(1);
      await pass(2 * MINUTE);
      expect(count()).toBe(3);
      act(() => setVisibility('hidden'));
      await pass(5 * MINUTE);
      expect(count()).toBe(3);
    });

    it('does without them where they are not kept any more', async () => {
      server.overrides.set('GET /api/v1/sites/1/power', () => {
        const [, from = '', to = ''] = server.periods.at(-1)?.split(' ') ?? [];
        return json(powerOf(from, { ...POWER, step_s: 900 }, 9, to));
      });
      await open(WEEK);
      zoomTo(1 / 7, 1.5 / 7);
      await pass(0);
      expect(powers()).toHaveLength(2);
      expect(values()).toEqual([15, 0, 0]);
      expect(course()).toContain('15分ごとの平均');
    });

    it('names the days that are visible', async () => {
      await open(WEEK);
      zoomTo(1.5 / 7, 2.95 / 7);
      const names = () =>
        within(screen.getByRole('list', { name: 'この週の日' }))
          .getAllByRole('listitem')
          .map((day) => [text(day), Math.round(Number.parseFloat(day.style.width.slice(5)))]);
      expect(names()).toEqual([
        ['8火', 34],
        ['9水', 66],
      ]);
      // A sliver of a day has no room for its name.
      zoomTo(0.32, 1);
      expect(names().map(([name]) => name)).toEqual(['9水']);
    });
  });
});

describe('another device', () => {
  it('is announced where it begins, since what flowed meanwhile is not counted', async () => {
    server.energy = { ...KNOWN, device_replaced: true };
    server.items = (start) => ({ device_replaced: start === '2026-12-21T03:00:00.000Z' });
    await open('/sites/1/history/day/2026-12-21');
    expect(totals()).toContain('合計＊');
    expect(totals()).toContain('＊機器を交換したため、');
    expect(rows().filter(([name]) => name?.includes('＊'))).toHaveLength(1);
    expect(rows()[13]?.[0]).toBe('12時＊1');
    expect(screen.getByText('＊1 機器を交換しました。')).toBeDefined();
  });
});

describe('a period without data', () => {
  const nothing = () => {
    server.energy = {};
    server.power = {};
  };

  it('says so, and why', async () => {
    nothing();
    await open('/sites/1/history/day/2026-12-20');
    expect(screen.getByText('この日の測定値はありません')).toBeDefined();
    expect(screen.queryByRole('region', { name: /の合計/ })).toBeNull();
    await press('今日');
    expect(screen.getByText('今日の測定値はまだありません')).toBeDefined();
  });

  it('says where its energy is, but only if it is anywhere', async () => {
    nothing();
    await open('/sites/1/history/day/2026-12-20');
    expect(screen.queryByText(/次に測定できたとき/)).toBeNull();
    server.summary = { energy_counted_later: true };
    await press('前の日');
    expect(screen.getByText(/次に測定できたときの分に含まれています/)).toBeDefined();
  });

  it('leads to the first one if it is before all others', async () => {
    nothing();
    await open('/sites/1/history/week/2020-01-01');
    expect(screen.getByText('この週の記録はありません')).toBeDefined();
    expect(isOff('前の週')).toBe(true);
    fireEvent.click(screen.getByRole('link', { name: '最初の記録を表示' }));
    await pass(0);
    expect(address()).toBe('/sites/1/history/week/2021-12-25');
  });

  it('is all there is in a new home, until there is something', async () => {
    nothing();
    server.extent = { first_day: null, last_day: null };
    await open();
    expect(screen.getByText('まだ記録がありません')).toBeDefined();
    server.extent = { first_day: '2026-12-24', last_day: '2026-12-24' };
    server.energy = KNOWN;
    server.power = POWER;
    await pass(2 * MINUTE);
    expect(totals()).toContain('発電12.3 kWh');
  });
});

describe('the energy of a day and a week', () => {
  const [POWER, ENERGY] = ['電力（kW）', '電力量（kWh）'];
  const day = '/sites/1/history/day/2026-12-20';
  /** An hour of that day in Japan. */
  const at = (hour: number, minutes = 0) =>
    new Date(Date.parse('2026-12-19T15:00:00Z') + (hour * 60 + minutes) * MINUTE).toISOString();
  const NOTHING: Partial<EnergyItem> = {
    ...{ pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null },
    ...{ charged_wh: null, discharged_wh: null, has_data: false, samples: 0 },
  };
  const isPressed = (name: string) => button(name).getAttribute('aria-pressed') === 'true';
  const key = (name: string) => fireEvent.keyDown(screen.getByRole('slider'), { key: name });
  /** What is written below the bars. */
  const labels = () =>
    [...document.querySelectorAll<HTMLElement>('ol[data-unit] > li')].map((label) => ({
      text: text(label),
      level: label.dataset.level,
    }));

  beforeEach(() => {
    server.items = (_, unit) => (unit === 'hour' ? { samples: 60 } : {});
  });

  it('is behind the power, and nothing more is fetched for it', async () => {
    await open(day);
    expect([isPressed(POWER), isPressed(ENERGY)]).toEqual([true, false]);
    expect([drawn.length, bars.length]).toEqual([4, 0]);
    const asked = server.requests.length;
    await press(ENERGY);
    expect(document.activeElement).toBe(button(ENERGY));
    expect(server.requests).toHaveLength(asked);
    // The same three charts as for a month.
    expect(bars.map(({ series }) => series.map(({ color }) => color))).toEqual([
      ...[
        ['--solar', '--house'],
        ['--grid', '--sold'],
        ['--battery', '--discharged'],
      ],
    ]);
    expect(bars[0]?.series[0]?.values).toEqual(Array(24).fill(12.34));
    expect(course()).toContain('1時間ごと');
    await press(POWER);
    expect(drawn.length).toBeGreaterThan(4);
  });

  it('stays chosen for other dates and kinds, and is not kept any longer', async () => {
    await open(day);
    await press(ENERGY);
    await press('前の日');
    expect([isPressed(ENERGY), bars.at(-1)?.count]).toEqual([true, 24]);
    await press('週');
    expect([isPressed(ENERGY), bars.at(-1)?.count]).toEqual([true, 7]);
    // Longer periods have nothing to choose.
    await press('月');
    expect(screen.queryByRole('button', { name: ENERGY })).toBeNull();
    await press('日');
    expect(isPressed(ENERGY)).toBe(true);
    expect(address()).toBe('/sites/1/history/day/2026-12-19');
    // Only the last home, as always.
    expect(Object.keys(localStorage)).toEqual(['nichikon.site']);
    cleanup();
    await open(day);
    expect(isPressed(POWER)).toBe(true);
  });

  it('has the hours, which lead nowhere', async () => {
    await open(day);
    await press(ENERGY);
    expect(value()).toMatch(/^23時～24時、発電 12.3 kWh、/);
    const slider = screen.getByRole('slider', { name: '時間ごとの値' });
    key('Home');
    key('Enter');
    fireEvent.click(slider, { detail: 0 });
    await pass(0);
    expect(address()).toBe(day);
    expect(value()).toMatch(/^0時～1時、/);
    // The mouse has no hand there.
    const width = 24 * 10 + (PLOT.left + PLOT.right) * 16;
    vi.spyOn(slider, 'getBoundingClientRect').mockReturnValue({ left: 0, width } as DOMRect);
    const mouse = { pointerType: 'mouse', isPrimary: true, clientX: PLOT.left * 16 + 35 };
    fireEvent.pointerMove(slider, mouse);
    expect(value()).toMatch(/^3時～4時、/);
    expect(slider.hasAttribute('data-leads')).toBe(false);
    // A finger leaves the values there, without a link.
    fireEvent.pointerDown(slider, { ...mouse, pointerType: 'touch' });
    fireEvent.pointerUp(slider, { ...mouse, pointerType: 'touch' });
    expect(document.querySelector('[class*=_readout_]')).not.toBeNull();
    expect(document.querySelector('[class*=_readout_] a')).toBeNull();
    key('Home');
    expect(document.querySelectorAll('ol[data-unit] a')).toHaveLength(0);
    expect(course()).toContain('押すと値を表示');
    expect(course()).not.toMatch(/リンク|クリック|Enter/);
    // Six hours are a step for the keys.
    key('PageUp');
    expect(value()).toMatch(/^6時～7時、/);
  });

  it('has 0, 6, 12 and 18 o’clock below it in any case', async () => {
    await open(day);
    await press(ENERGY);
    const always = labels().filter(({ level }) => level === '0');
    expect(always.map(({ text }) => text)).toEqual(['0時', '6時', '12時', '18時']);
    expect(labels()).toHaveLength(24);
    expect(bars[0]?.lines).toEqual([6, 12, 18]);
  });

  it('has room for the hours to come, and marks the present one', async () => {
    vi.setSystemTime(NOON + 20 * MINUTE);
    await open();
    await press(ENERGY);
    expect([bars[0]?.count, bars[0]?.series[0]?.values.length]).toEqual([24, 13]);
    expect(value()).toMatch(/^12時～13時（途中）、/);
    expect(labels()[12]?.text).toBe('途中12時');
    expect(labels()[13]?.text).toBe('13時');
    expect(screen.getByText('今')).toBeDefined();
  });

  it('says which hours are missing, and which one has their energy', async () => {
    server.items = (start) =>
      ({
        [at(3)]: { samples: 30, energy_until: at(3, 30) },
        [at(4)]: NOTHING,
        [at(5)]: NOTHING,
        [at(6)]: { samples: 40, gap_from: at(3, 30) },
      })[start] ?? { samples: 60 };
    await open(day);
    await press(ENERGY);
    expect(bars[0]?.series[0]?.values.slice(3, 7)).toEqual([12.34, null, null, 12.34]);
    expect(course()).toContain(
      '3時～4時の途中から6時～7時の途中まで測定が途切れました。その間の分は6時～7時の分に含まれています。',
    );
    expect(course()).toContain('測定値がない時間があります（4時～6時）。');
    key('Home');
    for (let hour = 0; hour < 4; hour++) key('ArrowRight');
    expect(value()).toBe('4時～5時、測定値がありません。');
    expect(labels()[6]?.text).toBe('＊6時');
  });

  it('has the marks of the hours in which something was different', async () => {
    server.events.periods = [
      { kind: 'mode', mode: 'green', code: null, start: at(0), end: at(2) },
      { kind: 'mode', mode: 'selling', code: null, start: at(2), end: at(4) },
    ];
    await open(day);
    await press(ENERGY);
    expect([...document.querySelectorAll('[class*=_lane_]')].map(text)).toEqual(['モード売電']);
    key('Home');
    for (let hour = 0; hour < 2; hour++) key('ArrowRight');
    expect(value()).toContain('売電モード');
  });

  it('has the days of a week, each of which leads to its own screen', async () => {
    await open('/sites/1/history/week/2026-12-16');
    await press(ENERGY);
    const days = within(screen.getByRole('list', { name: 'この週の日' }));
    expect(days.getAllByRole('link')).toHaveLength(7);
    expect(value()).toMatch(/^12月20日（日）、発電 12.3 kWh、/);
    expect(course()).toContain('クリックでその日を表示');
    key('Home');
    key('Enter');
    await pass(0);
    expect(address()).toBe('/sites/1/history/day/2026-12-14');
    // There, the hours are shown.
    expect(bars.at(-1)?.count).toBe(24);
  });

  it('is compared hour by hour', async () => {
    await open(`${day}?compare=previous`);
    await press(ENERGY);
    expect(bars.map(({ series }) => series.map(({ isPale }) => !!isPale))).toEqual([
      ...[
        [false, true],
        [false, true],
      ],
      ...[
        [false, false, true, true],
        [false, false, true, true],
      ],
    ]);
    expect(value()).toMatch(
      /^23時～24時、発電 12.3 kWh（前日 12.3 kWh）、.*、前日：12月19日（土） 23時～24時$/,
    );
  });

  it('is compared by the clock where the days are not equally long', async () => {
    server.users.alice = {
      password: '',
      sites: [{ ...HOME, timezone: 'Europe/Berlin' }],
    };
    // The clocks go back in the night to the 25th of October. Each hour has its number as its energy.
    const starts: Record<string, [string, number]> = {
      '2026-10-24': ['2026-10-23T22:00:00Z', 24],
      '2026-10-25': ['2026-10-24T22:00:00Z', 25],
    };
    server.overrides.set('GET /api/v1/sites/1/energy', () => {
      const [start = '', count = 0] = starts[server.periods.at(-1)?.split(' ')[1] ?? ''] ?? [];
      return json({
        items: Array.from({ length: count }, (_, index) => {
          const [from, to] = [index, index + 1].map((hour) =>
            new Date(Date.parse(start) + hour * 60 * MINUTE).toISOString(),
          ) as [string, string];
          const known = { ...KNOWN, samples: 60, pv_wh: index * 1000, energy_until: to };
          return { ...energyOf('2026-10-25', known), start: from, end: to };
        }),
      });
    });
    await open('/sites/1/history/day/2026-10-25?compare=previous');
    await press(ENERGY);
    const [own, other] = bars.at(-4)?.series.map(({ values }) => values) ?? [];
    expect(own).toEqual(Array.from({ length: 25 }, (_, index) => index));
    // The second 2時 has nothing beside it, and 3時 has 3時.
    expect(other?.slice(0, 6)).toEqual([0, 1, 2, null, 3, 4]);
    expect(other?.at(-1)).toBe(23);
    key('Home');
    for (let hour = 0; hour < 3; hour++) key('ArrowRight');
    expect(value()).toMatch(/^2時（2回目）～3時、.*、前日に2時（2回目）はありません。$/);
    cleanup();
    // The other way around, one hour of the longer day has no place.
    starts['2026-10-26'] = ['2026-10-25T23:00:00Z', 24];
    await open('/sites/1/history/day/2026-10-26?compare=previous');
    await press(ENERGY);
    expect(bars.at(-4)?.series[1]?.values.slice(0, 5)).toEqual([0, 1, 2, 4, 5]);
  });

  it('is a picture of the day before while the next one is loading, without its values', async () => {
    await open(day);
    await press(ENERGY);
    server.overrides.set('GET /api/v1/sites/1/energy', later().wait);
    act(() => button('前の日').click());
    await pass(HOLD_MS + 50);
    expect(title()).toBe('2026年12月19日（土）');
    expect(document.querySelector('[inert] [role=slider]')).not.toBeNull();
    expect(screen.getAllByText('読み込んでいます…').length).toBeGreaterThan(0);
  });

  it('says so if it cannot be fetched, while the power is there', async () => {
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await open(day);
    expect(drawn).toHaveLength(4);
    await press(ENERGY);
    expect(course()).toContain('推移を取得できません');
    server.overrides.clear();
    await pass(MINUTE);
    expect(bars).toHaveLength(3);
    // And the other way around.
    server.overrides.set('GET /api/v1/sites/1/power', () => failure(500, 'internal'));
    await press('前の日');
    expect(bars.at(-1)?.count).toBe(24);
    expect(course()).not.toContain('推移を取得できません');
    await press(POWER);
    expect(course()).toContain('推移を取得できません');
  });

  it('says so if there are readings, but no energy', async () => {
    server.energy = { ...NOTHING, has_data: true, samples: 60 };
    server.items = () => ({});
    await open(day);
    await press(ENERGY);
    expect(course()).toContain('この日の電力量は分かりません。');
  });
});

describe('the keys of the legends', () => {
  /** Those of the charts of the period, in the order of these. */
  const keys = (name: string) =>
    within(screen.getByRole('region', { name: '推移' })).getAllByRole('button', {
      name: `${name}を表示`,
    });
  const isOn = (name: string, index = 0) =>
    keys(name)[index]?.getAttribute('aria-pressed') === 'true';
  const turn = async (name: string, index = 0) => {
    fireEvent.click(keys(name)[index] as HTMLElement);
    await pass(0);
  };

  it('hide a line, and the values stay', async () => {
    await open('/sites/1/history/day/2026-12-20');
    const said = value();
    await turn('消費');
    expect(drawn).toHaveLength(5);
    expect(drawn.at(-1)?.series.map(({ color }) => color)).toEqual(['--solar']);
    expect(value()).toBe(said);
    await turn('下が売電');
    const grid = drawn.at(-1);
    // The highest of what was bought, and nothing below 0.
    expect([grid?.scale.min, grid?.scale.max]).toEqual([0, 2.5]);
    expect(grid?.series[0]?.values).toEqual([0.5, -1, null, 2.5]);
    // The state of charge is alone in its chart.
    expect(screen.queryByRole('button', { name: /残量/ })).toBeNull();
  });

  it('stay as they are for other dates, but not after all has gone', async () => {
    await open('/sites/1/history/day/2026-12-20');
    await turn('消費');
    await press('前の日');
    expect([isOn('発電'), isOn('消費')]).toEqual([true, false]);
    expect(address()).toBe('/sites/1/history/day/2026-12-19');
    // The bars are other charts.
    await press('電力量（kWh）');
    expect(isOn('消費')).toBe(true);
    await turn('発電');
    await press('月');
    expect(isOn('発電')).toBe(false);
    expect(bars.at(-1)?.series.length).toBeGreaterThan(0);
    await press('日');
    await press('電力（kW）');
    expect([isOn('発電'), isOn('消費')]).toEqual([true, false]);
    // Only the last home, as always.
    expect(Object.keys(localStorage)).toEqual(['nichikon.site']);
    cleanup();
    await open('/sites/1/history/day/2026-12-20');
    expect(isOn('消費')).toBe(true);
  });

  it('hide the other period in one chart', async () => {
    await open('/sites/1/history/day/2026-12-20?compare=previous');
    const PALE = '前日（12月19日）';
    expect(keys(PALE)).toHaveLength(5);
    await turn(PALE, 1);
    expect(keys(PALE).map((key) => key.getAttribute('aria-pressed'))).toEqual([
      ...['true', 'false', 'true', 'true', 'true'],
    ]);
    expect(drawn.at(-1)?.series.map(({ color, isPale }) => [color, !!isPale])).toEqual([
      ['--house', false],
    ]);
    // It is still among the values.
    expect(value()).toContain('（前日');
  });

  it('do not leave a chart empty when the comparison ends', async () => {
    await open('/sites/1/history/day/2026-12-20?compare=previous');
    await turn('消費');
    expect(drawn.at(-1)?.series.map(({ isPale }) => !!isPale)).toEqual([true]);
    drawn.length = 0;
    compareWith('なし');
    await pass(0);
    expect([isOn('発電'), isOn('消費')]).toEqual([true, true]);
    expect(drawn[0]?.series).toHaveLength(2);
  });
});

describe('comparing', () => {
  const comparison = () => section('比較');
  const chosen = () => compareList().textContent;
  const names = () => {
    const names = optionsOf('比較').map(text);
    fireEvent.keyDown(compareList(), { key: 'Escape' });
    return names;
  };
  const choose = async (name: string) => {
    compareWith(name);
    await pass(0);
  };
  const difference = (name: string) =>
    [...screen.getByRole('table', { name: '' }).querySelectorAll('tr')]
      .map((row) => [...row.children].map(text))
      .find(([first]) => first?.startsWith(name))
      ?.slice(1);
  const startOf = (date: string) => new Date(`${date}T00:00:00+09:00`).toISOString();
  const minutes = (from: string, to: string) =>
    (Date.parse(startOf(to)) - Date.parse(startOf(from))) / MINUTE;
  const remarks = () => [...document.querySelectorAll('[class*=_charts_] p')].map(text).join('\n');

  const NOTHING: Partial<EnergyItem> = {
    ...{ pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null },
    ...{ charged_wh: null, discharged_wh: null, has_data: false, samples: 0 },
  };

  beforeEach(() => {
    // Nothing is missing, and in the year 2025, everything was twice as much.
    const factor = (date: string) => (date < '2026' ? 2 : 1);
    server.totals = (from, to) => ({
      ...{ samples: minutes(from, to), gap_from: startOf(from) },
      ...{ pv_wh: 12_340 * factor(from), sold_wh: 3_085 * factor(from) },
    });
    server.items = (start, unit) => ({
      ...{ gap_from: start, samples: unit === 'hour' ? 60 : 1440 },
      pv_wh: 12_340 * factor(start),
    });
    server.curves = (from) => (from < '2026' ? { pv_power_w: [100, 5200, 300, 400, 500] } : {});
  });

  it('is off until it is chosen, and then in the address', async () => {
    await open('/sites/1/history/month/2026-11-10');
    expect(server.periods).toHaveLength(3);
    expect(chosen()).toBe('なし');
    expect(names()).toEqual(['なし', '前月', '前年の同じ月', '月を選ぶ…']);
    expect(screen.queryByRole('region', { name: '比較' })).toBeNull();
    await choose('前年の同じ月');
    expect(address()).toBe('/sites/1/history/month/2026-11-10?compare=year');
    expect(document.activeElement).toBe(compareList());
    expect(server.periods.slice(3)).toEqual(['energy 2025-11-01 2025-12-01 day']);
    expect(comparison()).toContain('対象：2025年11月');
    expect(difference('発電')).toEqual(['370.2', '740.4', '370.2 kWh少ない−370.2 −50%']);
    expect(difference('自給率')).toEqual(['75', '75', '同じ±0 ポイント']);
    await choose('なし');
    expect(address()).toBe('/sites/1/history/month/2026-11-10');
    expect(screen.queryByRole('region', { name: '比較' })).toBeNull();
  });

  it('has shares without their unit, and no points between those that are nearly the same', async () => {
    server.items = (start, unit) => ({
      ...{ gap_from: start, samples: unit === 'hour' ? 60 : 1440 },
      ...{ house_wh: 20_000, bought_wh: start < '2026' ? 0 : 80 },
    });
    await open('/sites/1/history/month/2026-11-10?compare=year');
    expect(difference('自給率')).toEqual(['99以上', '100', 'ほぼ同じ ほぼ同じ']);
  });

  it('stays on the way to other periods, kinds and homes, and back', async () => {
    await open('/sites/1/history/month/2026-11-10?compare=year');
    await press('前の月');
    expect(address()).toBe('/sites/1/history/month/2026-10-10?compare=year');
    expect(comparison()).toContain('対象：2025年10月');
    await press('週');
    expect(address()).toBe('/sites/1/history/week/2026-10-10?compare=year');
    // The days of the week are the same.
    expect(comparison()).toContain(
      '対象：2025年10月6日（月）～10月12日（日）（曜日をそろえた52週前）',
    );
    expect(homeLink('実家').getAttribute('href')).toBe(
      '/sites/2/history/week/2026-10-10?compare=year',
    );
    await press('全期間');
    expect(screen.queryByRole('region', { name: '比較' })).toBeNull();
    expect(screen.queryByRole('combobox', { name: '比較' })).toBeNull();
    await press('日');
    expect(address()).toBe('/sites/1/history/day/2026-10-10?compare=year');
    act(() => navigate(-4));
    await pass(0);
    expect(address()).toBe('/sites/1/history/month/2026-11-10?compare=year');
    expect(chosen()).toBe('前年の同じ月');
    for (const name of [/11月5日/, /11月30日/]) {
      const links = screen.getAllByRole('link', { name });
      expect(links[0]?.getAttribute('href')).toMatch(
        /^\/sites\/1\/history\/day\/.*\?compare=year$/,
      );
    }
  });

  it('is with the year before for a year, however it was chosen', async () => {
    await open('/sites/1/history/year/2025-11-10?compare=previous');
    expect(chosen()).toBe('前年');
    expect(comparison()).toContain('対象：2024年');
    // Going on to a month, it is again what was chosen.
    await press('月');
    expect(chosen()).toBe('前月');
  });

  it('is up to yesterday for a period that is not over, and says so', async () => {
    await open('/sites/1/history/month?compare=previous');
    expect(server.periods.slice(-4).sort()).toEqual([
      'energy 2026-11-01 2026-12-01 day',
      'energy 2026-12-01 2027-01-01 day',
      'periods 2026-12-01 2027-01-01',
      'summary 2026-12-01 2027-01-01',
    ]);
    expect(comparison()).toContain('対象：11月、途中のため1日～23日');
    expect(difference('発電')).toEqual(['283.8', '283.8', '同じ±0.0']);
    // The totals go on to the present, and stay.
    expect(totals()).toContain('発電12.3 kWh');
  });

  it('says of each which part it is if the other one is shorter', async () => {
    vi.setSystemTime(Date.parse('2026-03-31T03:00:00Z'));
    server.extent = { first_day: '2021-12-25', last_day: '2026-03-31' };
    await open('/sites/1/history/month?compare=previous');
    expect(comparison()).toContain('対象：2月、途中のためこの月は1日～30日、前月は1日～28日');
    expect(comparison()).toContain('期間の長さが違うため（30日と28日）、');
    cleanup();
    server.items = (start) => (start < '2026-02-28T15' ? NOTHING : {});
    await open('/sites/1/history/month?compare=previous');
    expect(comparison()).toContain('前月（1日～28日）の測定値はありません。');
  });

  it('waits after midnight for all of the day that has just ended', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:57:00Z'));
    await open('/sites/1/history/month?compare=previous');
    expect(comparison()).toContain('1日～23日');
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(503, 'unavailable'));
    await pass(4 * MINUTE);
    expect(comparison()).toContain('1日～24日');
    expect(difference('発電')?.slice(0, 2)).toEqual(['－', '－']);
    server.overrides.clear();
    await pass(2 * MINUTE);
    expect(difference('発電')?.[0]).toBe('296.2');
  });

  it('names the part of the other one that has no value', async () => {
    const { items } = server;
    server.items = (start, unit) =>
      '2026-10-31' <= start && start < '2026-11-23' ? NOTHING : items(start, unit);
    await open('/sites/1/history/month?compare=previous');
    // Its last days have some, and bars.
    expect(comparison()).toContain('前月（1日～23日）の測定値はありません。');
    expect(comparison()).not.toContain('このため');
    expect(bars.at(-4)?.series[1]?.values[28]).toBe(12.34);
  });

  it('replaces the totals of a period that is over, and leaves what is to know about them', async () => {
    const { start, end } = { start: startOf('2026-11-01'), end: startOf('2026-12-01') };
    const energy = energyOf('2026-11-01', { ...KNOWN, gap_from: start, resets: 1 });
    server.overrides.set('GET /api/v1/sites/1/summary', () =>
      json(summaryOf({ ...energy, end, energy_until: end }, { is_partial: true })),
    );
    await open('/sites/1/history/month/2026-11-10?compare=previous');
    expect(totals()).toContain('この月の合計＊');
    expect(totals()).toContain('一部欠測');
    expect(totals()).toContain('＊機器の積算値が');
    expect(totals()).not.toMatch(/発電|自給率/);
    expect(comparison()).toMatch(/kWh.*発電370\.2.*自給率%/);
    // Once for all, and not in each row.
    expect(comparison().match(/kWh/g)).toHaveLength(1 + 6);
    await choose('なし');
    expect(totals()).toMatch(/自給率.*発電/);
  });

  it('is made of the days of a year', async () => {
    await open('/sites/1/history/year?compare=year');
    expect(server.periods.filter((name) => name.endsWith(' day')).sort()).toEqual([
      'energy 2025-01-01 2025-12-24 day',
      'energy 2026-01-01 2026-12-24 day',
    ]);
    expect(comparison()).toContain('途中のため1月1日～12月23日');
    // 357 days of each. The first one begins in the year before for the server here, and has twice as much.
    expect(difference('発電')?.slice(0, 2)).toEqual(['4417.7', '8810.8']);
  });

  it('says that the other one is all of it beside a bar that is not over', async () => {
    await open('/sites/1/history/month?compare=previous');
    expect(value()).toMatch(/、前月：11月24日（火）（1日分）$/);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'ArrowLeft' });
    expect(value()).toMatch(/、前月：11月23日（月）$/);
    cleanup();
    await open('/sites/1/history/year?compare=year');
    expect(value()).toMatch(/、前年：2025年12月（1か月分）$/);
  });

  it('says what is special of a bar of the other one', async () => {
    const { items } = server;
    server.items = (start, unit) => ({
      ...items(start, unit),
      ...(start === '2026-10-29T15:00:00.000Z' && { gap_from: '2026-10-26T03:00:00Z' }),
    });
    await open('/sites/1/history/month/2026-11-10?compare=previous');
    expect(value()).toMatch(
      /、前月：測定が途切れていた間の分も含まれています。、前月：10月30日（金）$/,
    );
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'ArrowLeft' });
    expect(value()).not.toContain('途切れ');
  });

  it('leaves out the kWh of the battery, for which there is no room', async () => {
    server.power = { ...POWER, dischargeable_wh: [5000, 5100, null, 5240] };
    await open('/sites/1/history/day');
    expect(value()).toContain('残量 42%（5.2 kWh）');
    await choose('前日');
    expect(value()).toMatch(/残量 42%（前日 /);
    expect(value()).not.toContain('kWh');
  });

  it('names what flowed the other way in the other period', async () => {
    server.curves = (from) => ({ grid_power_w: [from < '2026' ? 1000 : -500] });
    await open('/sites/1/history/day/2026-12-20?compare=year');
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    expect(value()).toContain('買電 0.50 kW（前年 売電 1.00 kW）');
  });

  it('reads the same time where only a part has finer values', async () => {
    const values = (count: number, value: (index: number) => number) => ({
      step_s: (7 * 86_400) / count,
      pv_power_w: Array.from({ length: count }, (_, index) => value(index)),
    });
    server.curves = (from, to) => {
      const isDay = Date.parse(to) - Date.parse(from) === DAY;
      if (isDay) return { ...values(1440, () => 9000), step_s: 60 };
      return values(672, (index) => (from < '2026-12-07' ? 10 * index : 0));
    };
    await open('/sites/1/history/week/2026-12-07?compare=previous');
    zoomTo(2.2 / 7, 2.8 / 7);
    await pass(0);
    expect(drawn.at(-1)?.offset).toBe(2 * 1440);
    // The last minute that is visible is in the 77th quarter of the third day.
    expect(value()).toMatch(/^12月9日（水） 19:11、発電 9.00 kW（前週 2.68 kW）/);
    expect(value()).toMatch(/、前週：12月2日（水） 19:00～19:15$/);
  });

  it('cannot be chosen where there is nothing to show, but keeps its place', async () => {
    const isGone = () => compareList().closest('[data-none]') !== null;
    await open('/sites/1/history/day/2026-12-20');
    expect(isGone()).toBe(false);
    cleanup();
    await open('/sites/1/history/day/2027-01-05');
    expect(screen.getByText('この日はまだ始まっていません')).toBeDefined();
    expect(isGone()).toBe(true);
  });

  it('stays while nobody is looking', async () => {
    await open('/sites/1/history/month?compare=previous');
    act(() => setVisibility('hidden'));
    const { length } = server.periods;
    // Not even for something else that is chosen meanwhile.
    compareWith('前年の同じ月');
    await pass(MINUTE);
    expect(server.periods).toHaveLength(length);
    compareWith('前月');
    await pass(0);
    expect(difference('発電')?.[1]).toBe('283.8');
    expect(bars.at(-1)?.series).toHaveLength(4);
    act(() => setVisibility('visible'));
  });

  it('is waited for with the rest of another period, for a moment', async () => {
    await open('/sites/1/history/month/2026-11-10?compare=year');
    const get = server.overrides;
    const slow = later();
    let count = 0;
    get.set('GET /api/v1/sites/1/energy', () => {
      // The first one is that of the period itself.
      if (count++ === 0) return json({ items: [] });
      return slow.wait();
    });
    act(() => button('前の月').click());
    await pass(HOLD_MS / 2);
    expect(title()).toBe('2026年11月');
    await pass(HOLD_MS);
    expect(title()).toBe('2026年10月');
  });

  it('is with one that has the first day at its end, and not with one that ended before it', async () => {
    server.extent = { first_day: '2026-11-01', last_day: '2026-12-24' };
    await open('/sites/1/history/month/2026-11-10?compare=previous');
    expect(comparison()).toContain('2026年10月の記録はありません。');
    expect(bars.at(-1)?.series).toHaveLength(2);
    server.extent = { first_day: '2026-10-31', last_day: '2026-12-24' };
    cleanup();
    await open('/sites/1/history/month/2026-11-10?compare=previous');
    expect(comparison()).toContain('対象：10月');
  });

  it('is up to the last full hour for the present day', async () => {
    await open('/sites/1/history?compare=year');
    expect(server.periods).toContain('energy 2025-12-24 2025-12-25 hour');
    // The hour that ends at noon is over, but not counted yet.
    expect(comparison()).toContain('途中のため0時～11時');
    expect(difference('発電')).toEqual(['135.7', '271.5', expect.stringMatching(/−135.8 −50%$/)]);
    await pass(3 * MINUTE);
    expect(comparison()).toContain('0時～12時');
    expect(server.periods.some((name) => name.startsWith('summary 2025'))).toBe(false);
  });

  it('waits for something that is over', async () => {
    vi.setSystemTime(Date.parse('2026-11-30T15:30:00Z'));
    await open('/sites/1/history/month?compare=previous');
    expect(comparison()).toContain('最初の1日が終わると比較できます。');
    await press('日');
    expect(comparison()).toContain('最初の1時間が終わると比較できます。');
  });

  it('has nothing for the 29th of February, and none before the first record', async () => {
    await open('/sites/1/history/day/2024-02-29?compare=year');
    expect(comparison()).toContain('前年に2月29日はありません。');
    expect(drawn).toHaveLength(4);
    cleanup();
    await open('/sites/1/history/month/2021-12-26?compare=previous');
    await pass(0);
    expect(comparison()).toContain(
      '2021年11月の記録はありません。記録は2021年12月25日（土）に始まりました。',
    );
  });

  it('does not show a difference that would mislead', async () => {
    const { items } = server;
    server.items = (start, unit) => ({
      ...items(start, unit),
      ...(start === '2026-09-30T15:00:00.000Z' && { gap_from: '2026-09-28T00:00:00Z' }),
    });
    await open('/sites/1/history/month/2026-11-10?compare=previous');
    expect(comparison()).toContain(
      '前月の値には、その前に測定が途切れていた間の分も含まれています。',
    );
    // The place of the difference leads to the reason, for the eye and for screen readers.
    expect(difference('発電')).toEqual([
      '370.2',
      '382.5',
      '差は表示できません。理由は表の下にあります－※',
    ]);
    expect(comparison()).toContain('※前月の値には');
  });

  it('draws both, on one scale, each quantity on its own', async () => {
    await open('/sites/1/history/month/2026-11-10?compare=year');
    const last = bars.slice(-4);
    expect(
      last.map(({ series }) => series.map(({ color, side, isPale }) => [color, side, !!isPale])),
    ).toEqual([
      [
        ['--solar', undefined, false],
        ['--solar', undefined, true],
      ],
      [
        ['--house', undefined, false],
        ['--house', undefined, true],
      ],
      [
        ['--grid', 'up', false],
        ['--sold', 'down', false],
        ['--grid', 'up', true],
        ['--sold', 'down', true],
      ],
      [
        ['--battery', 'up', false],
        ['--discharged', 'down', false],
        ['--battery', 'up', true],
        ['--discharged', 'down', true],
      ],
    ]);
    expect(last[0]?.scale.max).toBe(30);
    expect(last[0]?.series.map(({ values }) => values[4])).toEqual([12.34, 24.68]);
    expect(value()).toMatch(
      /^11月30日（月）、発電 12.3 kWh（前年 24.7 kWh）、.*、前年：2025年11月30日（日）$/,
    );
    expect(course()).toContain('発電前年（2025年11月）（kWh）');
  });

  it('can be read after the present day, and says which day there is not', async () => {
    await open('/sites/1/history/month?compare=previous');
    expect(value()).toMatch(/^12月24日（木）（途中）、/);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'End' });
    // November has 30 days.
    expect(value()).toMatch(/^12月30日（水）、発電 －（前月 12.3 kWh）、.*、前月：11月30日（月）$/);
    cleanup();
    await open('/sites/1/history/month/2026-10-05?compare=previous');
    expect(value()).toMatch(/^10月31日（土）、発電 12.3 kWh、.*、前月に31日はありません。$/);
    expect(bars.at(-1)?.series[2]?.values).toHaveLength(30);
    cleanup();
    await open('/sites/1/history/month/2026-11-05?compare=previous');
    // The 31st of October has no place there.
    expect(bars.at(-1)?.series.map(({ values }) => values.length)).toEqual([30, 30, 30, 30]);
  });

  it('reads the longer steps of an old day at the same time', async () => {
    server.curves = (from) =>
      from < '2026'
        ? { step_s: 900, pv_power_w: [100, 5200] }
        : { pv_power_w: Array(30).fill(900) };
    await open('/sites/1/history/day/2026-12-20?compare=year');
    const [here, there] = drawn.at(-5)?.series ?? [];
    expect([here?.stepMinutes, there?.stepMinutes]).toEqual([undefined, 15]);
    expect(value()).toMatch(
      /^0:29、発電 0.90 kW（前年 5.20 kW）、.*、前年：2025年12月20日（土） 0:15～0:30$/,
    );
  });

  it('draws the lines of both days, at the same time of the day', async () => {
    await open('/sites/1/history/day/2026-12-20?compare=year');
    const last = drawn.slice(-5);
    expect(last.map(({ series }) => series.map(({ isPale }) => !!isPale))).toEqual(
      Array.from({ length: 5 }, () => [false, true]),
    );
    // Of the higher one.
    expect(last[0]?.scale.max).toBe(6);
    expect(last[0]?.series[1]?.values.slice(0, 2)).toEqual([0.1, 5.2]);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    expect(value()).toMatch(
      /^0:00、発電 0.00 kW（前年 0.10 kW）、.*、前年：2025年12月20日（土） 0:00$/,
    );
  });

  it('reads what is still to come of the day before', async () => {
    server.curves = (from) =>
      from === '2026-12-23' ? { pv_power_w: Array.from({ length: 1440 }, () => 700) } : {};
    await open('/sites/1/history?compare=previous');
    expect(value()).toMatch(/^0:03、/);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'End' });
    expect(value()).toMatch(/^23:59、発電 －（前日 0.70 kW）/);
  });

  it('is with any day that is pressed in the calendar', async () => {
    await open('/sites/1/history/day/2026-12-20');
    expect(names()).toEqual(['なし', '前日', '前年の同じ日', '日付を選ぶ…']);
    await choose('日付を選ぶ…');
    // Nothing is chosen yet.
    expect(address()).toBe('/sites/1/history/day/2026-12-20');
    expect(within(openDialog() as HTMLElement).getByRole('heading').textContent).toBe(
      '比較する日を選ぶ',
    );
    expect(document.activeElement).toBe(button('2026年12月19日（土）'));
    expect(button('2026年12月25日（金）').getAttribute('aria-disabled')).toBe('true');
    await press('2026年12月3日（木）');
    expect(address()).toBe('/sites/1/history/day/2026-12-20?compare=2026-12-03');
    expect([openDialog(), document.activeElement]).toEqual([null, compareList()]);
    expect(chosen()).toBe('12月3日');
    expect(comparison()).toContain('対象：12月3日（木）');
    expect(course()).toContain('発電比較（12月3日）（kW）');
    // It can be chosen again, and begins with what is compared.
    expect(names()).toEqual(['なし', '前日', '前年の同じ日', '12月3日', '日付を選ぶ…']);
    await choose('日付を選ぶ…');
    expect(document.activeElement).toBe(button('2026年12月3日（木）'));
    await press('前の月');
    await press('閉じる');
    expect(address()).toBe('/sites/1/history/day/2026-12-20?compare=2026-12-03');
    expect([chosen(), document.activeElement]).toEqual(['12月3日', compareList()]);
    // What is only looked at is forgotten.
    await choose('日付を選ぶ…');
    expect(document.activeElement).toBe(button('2026年12月3日（木）'));
    // Later than the one on the screen.
    await press('2026年12月23日（水）');
    expect(address()).toBe('/sites/1/history/day/2026-12-20?compare=2026-12-23');
    expect(comparison()).toContain('対象：12月23日（水）');
    await choose('前日');
    expect(names()).toHaveLength(4);
  });

  it('is with any day of the field of a phone', async () => {
    beOnPhone();
    await open('/sites/1/history/week/2026-12-10?compare=previous');
    await choose('日付を選ぶ…');
    expect((compareList() as HTMLSelectElement).value).toBe('previous');
    expect([dateField().value, dateField().min, dateField().max]).toEqual([
      ...['2026-12-03', '2021-12-25', '2026-12-24'],
    ]);
    fireEvent.change(dateField(), { target: { value: '2025-03-04' } });
    await press('比較');
    expect(address()).toBe('/sites/1/history/week/2026-12-10?compare=2025-03-04');
    expect([openDialog(), document.activeElement]).toEqual([null, compareList()]);
    expect((compareList() as HTMLSelectElement).selectedOptions[0]?.text).toBe('2025年3月3日の週');
    expect(comparison()).toContain('対象：2025年3月3日（月）～3月9日（日）');
  });

  it('is with any month and any year', async () => {
    await open('/sites/1/history/month/2026-03-31');
    await choose('月を選ぶ…');
    // As with the month itself, one goes there with a button.
    expect(control('月').textContent).toBe('2月');
    chooseIn('月', '10月');
    await press('比較');
    expect(address()).toBe('/sites/1/history/month/2026-03-31?compare=2026-10-28');
    expect([chosen(), difference('発電')?.[0]]).toEqual(['10月', '382.5']);
    await press('年');
    expect(names()).toEqual(['なし', '前年', '2026年', '年を選ぶ…']);
    await choose('年を選ぶ…');
    chooseIn('年', '2023年');
    await press('比較');
    expect(address()).toBe('/sites/1/history/year/2026-03-31?compare=2023-10-28');
    expect(comparison()).toContain('対象：2023年、途中のため1月1日～12月23日で比較');
  });

  it('is opened and closed with the keyboard', async () => {
    await open('/sites/1/history/day/2026-12-20');
    act(() => compareList().focus());
    const press = (key: string) =>
      fireEvent.keyDown(document.activeElement as HTMLElement, { key });
    press('End');
    press('Enter');
    expect(document.activeElement).toBe(button('2026年12月19日（土）'));
    // What a browser does with Escape.
    act(() => openDialog()?.close());
    await pass(0);
    expect(document.activeElement).toBe(compareList());
    expect(address()).toBe('/sites/1/history/day/2026-12-20');
  });

  it('stays with the day that was chosen on the way to other periods and kinds', async () => {
    await open('/sites/1/history/day/2026-01-02?compare=2026-12-03');
    await press('前の日');
    await press('前の日');
    expect(address()).toBe('/sites/1/history/day/2025-12-31?compare=2026-12-03');
    expect([chosen(), comparison()]).toEqual([
      ...['2026年12月3日', expect.stringContaining('対象：2026年12月3日（木）')],
    ]);
    await press('週');
    expect(address()).toBe('/sites/1/history/week/2025-12-31?compare=2026-12-03');
    expect(comparison()).toContain('対象：2026年11月30日（月）～12月6日（日）');
    await press('月');
    expect(comparison()).toContain('対象：2026年12月、途中のため1日～23日で比較');
    await press('年');
    expect(comparison()).toContain('対象：2026年、途中のため1月1日～12月23日で比較');
    await press('全期間');
    expect(screen.queryByRole('combobox', { name: '比較' })).toBeNull();
    await press('日');
    expect(address()).toBe('/sites/1/history/day/2025-12-31?compare=2026-12-03');
    expect(chosen()).toBe('2026年12月3日');
  });

  it.each(['2026-12-25', '2026-02-30', '2026-12-3', 'yesterday'])(
    'is off if there is no such day in the address, or not yet: %s',
    async (date) => {
      await open(`/sites/1/history/day/2026-12-20?compare=${date}`);
      expect(chosen()).toBe('なし');
      expect(screen.queryByRole('region', { name: '比較' })).toBeNull();
      expect(server.periods).toHaveLength(4);
    },
  );

  it('says when the records began if the day in the address is before that', async () => {
    await open('/sites/1/history/day/2026-12-20?compare=2021-12-24');
    expect(chosen()).toBe('2021年12月24日');
    expect(comparison()).toContain(
      '2021年12月24日（金）の記録はありません。記録は2021年12月25日（土）に始まりました。',
    );
    expect(drawn.at(-1)?.series).toHaveLength(1);
  });

  it('says so if both are the same, and keeps the place of everything', async () => {
    await open('/sites/1/history/day/2026-12-04?compare=2026-12-03');
    const charts = () => course().match(/（kW）/g);
    // Beside the button that has the same.
    expect(charts()).toHaveLength(5);
    await press('前の日');
    expect(address()).toBe('/sites/1/history/day/2026-12-03?compare=2026-12-03');
    expect(comparison()).toContain('表示中の日と同じです。比較するには、別の日を選んでください。');
    expect(comparison()).not.toMatch(/対象|差|－/);
    expect(difference('発電')?.map((cell) => cell.trim())).toEqual(['12.3', '', '']);
    // One line in each chart. They are as many as beside another day, and nothing more is fetched.
    expect(drawn.slice(-5).map(({ series }) => series.length)).toEqual([1, 1, 1, 1, 1]);
    expect(charts()).toHaveLength(5);
    expect(course()).not.toContain('12月3日');
    expect(value()).not.toContain('12月3日');
    expect(server.periods.filter((name) => name === 'energy 2026-12-03 2026-12-04 hour')).toEqual([
      'energy 2026-12-03 2026-12-04 hour',
    ]);
    await press('電力量（kWh）');
    // The bars stay as narrow as beside others.
    const pale = bars.slice(-4).flatMap(({ series }) => series.filter(({ isPale }) => isPale));
    expect(pale.map(({ values }) => values)).toEqual([[], [], [], [], [], []]);
    await press('前の日');
    expect(comparison()).toContain('対象：12月3日（木）');
    for (const [kind, name] of [
      ['週', '週'],
      ['月', '月'],
      ['年', '年'],
    ] as const) {
      await press(kind);
      expect(comparison()).toContain(
        `表示中の${name}と同じです。比較するには、別の${name}を選んでください。`,
      );
    }
  });

  it('is up to the last full hour of the present day if that is the other one', async () => {
    const hours = { '2026-12-23': 1000, '2026-12-24': 3000 };
    server.items = (start, unit) => {
      const date = new Date(Date.parse(start) + 9 * 60 * MINUTE).toISOString().slice(0, 10);
      return {
        ...{ gap_from: start, samples: unit === 'hour' ? 60 : 1440 },
        pv_wh: hours[date as keyof typeof hours] ?? 0,
      };
    };
    await open('/sites/1/history/day/2026-12-23?compare=2026-12-24');
    expect(comparison()).toContain('対象：12月24日（木）、途中のため0時～11時で比較');
    expect(difference('発電')).toEqual([...['11.0', '33.0', expect.stringMatching(/−22.0 −67%$/)]]);
    // All of the day itself is above.
    expect(totals()).toContain('発電12.3 kWh');
    await pass(3 * MINUTE);
    expect(comparison()).toContain('0時～12時');
    expect(difference('発電')?.slice(0, 2)).toEqual(['12.0', '36.0']);
  });

  it('is up to yesterday if the other one is not over', async () => {
    await open('/sites/1/history/month/2026-10-10?compare=2026-12-24');
    expect(comparison()).toContain('対象：12月、途中のため1日～23日で比較');
    // 23 days of each.
    expect(difference('発電')).toEqual(['283.8', '283.8', '同じ±0.0']);
    expect(totals()).toContain('発電12.3 kWh');
    await press('週');
    expect(comparison()).toContain('途中のため月曜日～水曜日で比較');
    expect(difference('発電')?.slice(0, 2)).toEqual(['37.0', '37.0']);
    cleanup();
    server.periods.length = 0;
    await open('/sites/1/history/year/2024-10-10?compare=2026-12-24');
    expect(server.periods.filter((name) => name.endsWith(' day')).sort()).toEqual([
      'energy 2024-01-01 2024-12-24 day',
      'energy 2026-01-01 2026-12-24 day',
    ]);
    expect(comparison()).toContain('途中のため1月1日～12月23日で比較');
    // The year 2024 has a day more.
    expect(comparison()).not.toContain('期間の長さが違う');
  });

  it('says of each which part it is if the other one is longer, and is not over', async () => {
    vi.setSystemTime(Date.parse('2026-03-31T03:00:00Z'));
    server.extent = { first_day: '2021-12-25', last_day: '2026-03-31' };
    await open('/sites/1/history/month/2026-02-10?compare=2026-03-31');
    expect(comparison()).toContain('対象：3月、途中のためこの月は1日～28日、3月は1日～30日で比較');
    expect(comparison()).toContain('期間の長さが違うため（28日と30日）、');
    expect(difference('発電')?.[2]).not.toContain('%');
  });

  it('waits after midnight for the end of the other one as well', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:57:00Z'));
    await open('/sites/1/history/month/2026-11-10?compare=2026-12-24');
    expect(comparison()).toContain('1日～23日');
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(503, 'unavailable'));
    await pass(4 * MINUTE);
    expect(comparison()).toContain('1日～24日');
    expect(difference('発電')?.slice(0, 2)).toEqual(['－', '－']);
    server.overrides.clear();
    await pass(2 * MINUTE);
    expect(difference('発電')?.slice(0, 2)).toEqual(['296.2', '296.2']);
  });

  it('waits for something that is over in the other one, and says of which', async () => {
    vi.setSystemTime(Date.parse('2026-11-30T15:30:00Z'));
    await open('/sites/1/history/month/2026-11-10?compare=2026-12-01');
    expect(comparison()).toContain('12月の最初の1日が終わると比較できます。');
    await press('日');
    expect(comparison()).toContain('12月1日の最初の1時間が終わると比較できます。');
  });

  it('says what is still to come of the other one', async () => {
    await open('/sites/1/history/month/2026-10-10?compare=2026-12-24');
    expect(value()).toMatch(
      /^10月31日（土）、発電 12.3 kWh、.*、比較：12月31日（木）（これから）$/,
    );
    expect(bars.at(-4)?.series.map(({ values }) => values.length)).toEqual([31, 24]);
    for (let day = 31; day > 24; day--) {
      fireEvent.keyDown(screen.getByRole('slider'), { key: 'ArrowLeft' });
    }
    expect(value()).toMatch(/（12月 12.3 kWh）.*、比較：12月24日（木）（途中）$/);
    cleanup();
    server.curves = () => ({ pv_power_w: Array(1440).fill(700) });
    server.overrides.set('GET /api/v1/sites/1/power', () => {
      const isToday = server.periods.at(-1)?.includes('2026-12-24 ');
      return json(
        powerOf(isToday ? '2026-12-24' : '2026-12-23', {
          ...{ pv_power_w: Array(isToday ? 720 : 1440).fill(700) },
        }),
      );
    });
    await open('/sites/1/history/day/2026-12-23?compare=2026-12-24');
    expect(value()).toMatch(/^23:59、発電 0.70 kW、.*、比較：12月24日（木）（これから）$/);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    expect(value()).toMatch(
      /^0:00、発電 0.70 kW（12月24日 0.70 kW）.*、比較：12月24日（木） 0:00$/,
    );
  });

  it('is by the clock with a day of 23 or 25 hours, also if that is not over', async () => {
    server.users.alice = {
      password: '',
      sites: [{ ...HOME, timezone: 'Europe/Berlin' }],
    };
    // Each hour has 1 kWh.
    const starts: Record<string, [string, number]> = {
      '2026-03-29': ['2026-03-28T23:00:00Z', 23],
      '2026-10-24': ['2026-10-23T22:00:00Z', 24],
      '2026-10-25': ['2026-10-24T22:00:00Z', 25],
    };
    server.overrides.set('GET /api/v1/sites/1/energy', () => {
      const [start = '', count = 0] = starts[server.periods.at(-1)?.split(' ')[1] ?? ''] ?? [];
      const all = Array.from({ length: count }, (_, index) => {
        const [from, to] = [index, index + 1].map((hour) =>
          new Date(Date.parse(start) + hour * 60 * MINUTE).toISOString(),
        ) as [string, string];
        const known = { ...KNOWN, samples: 60, pv_wh: 1000, gap_from: from, energy_until: to };
        return { ...energyOf('2026-10-25', known), start: from, end: to };
      });
      return json({ items: all.filter(({ start }) => Date.parse(start) <= Date.now()) });
    });
    await open('/sites/1/history/day/2026-03-29?compare=2026-10-25');
    expect(difference('発電')?.slice(0, 2)).toEqual(['23.0', '25.0']);
    expect(comparison()).toContain('期間の長さが違うため（23時間と25時間）、');
    cleanup();
    // 4:30 on the day on which the clocks went back: five hours are over there, and four of another day.
    vi.setSystemTime(Date.parse('2026-10-25T03:30:00Z'));
    await open('/sites/1/history/day/2026-10-24?compare=2026-10-25');
    expect(comparison()).toContain('途中のため0時～4時で比較');
    expect(difference('発電')?.slice(0, 2)).toEqual(['4.0', '5.0']);
  });

  it('leaves the period as it is while the other one is loading, or fails', async () => {
    await open('/sites/1/history/month/2026-11-10');
    const { answer, wait } = later();
    server.overrides.set('GET /api/v1/sites/1/energy', wait);
    await choose('前月');
    expect(rows()).toHaveLength(31);
    // What is known of it is there, and the rest has its place.
    expect(difference('発電')).toEqual(['12.3', '－', '差は表示できません－']);
    expect(comparison()).not.toContain('取得できません');
    answer(failure(500, 'internal'));
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await pass(MINUTE);
    expect(comparison()).toContain('比較する値を取得できません。自動でもう一度試します。');
    expect(remarks()).toContain('前月の値を取得できません。自動でもう一度試します。');
    // The bars of the period itself are there.
    expect(bars.at(-4)?.series[0]?.values[4]).toBe(12.34);
    expect(difference('発電')?.[0]).toBe('12.3');
    server.overrides.clear();
    await pass(MINUTE);
    // October has a day more.
    expect(difference('発電')?.[2]).toContain('−12.3');
    expect(remarks()).not.toContain('取得できません');
  });
});

describe('marks', () => {
  const event = (kind: Periods['periods'][number]['kind'], from: string, to: string) => ({
    ...{ kind, start: `${from}:00+09:00`, end: `${to}:00+09:00` },
    mode: kind === 'mode' ? ('selling' as const) : null,
    code: kind === 'fault' ? 101 : null,
  });
  const lanes = () => [...document.querySelectorAll('[class*=_lane_]')].map(text);

  it('are behind and below the curves, and in what is said', async () => {
    server.events.periods = [
      event('missing', '2026-12-20T10:00', '2026-12-20T11:00'),
      event('fault', '2026-12-20T00:01', '2026-12-20T00:03'),
      event('mode', '2026-12-20T00:00', '2026-12-20T12:00'),
    ];
    await open('/sites/1/history/day/2026-12-20');
    expect(lanes()).toEqual(['モード売電', '異常']);
    const looks = (look: string) => document.querySelectorAll(`[class*=_mark_][data-look=${look}]`);
    // In each of the four charts.
    expect([looks('missing').length, looks('tint').length]).toEqual([4, 4]);
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    expect(value()).toMatch(/、モード：売電モード$/);
    fireEvent.keyDown(screen.getByRole('slider'), { key: '+' });
    expect(course()).toContain('異常：0:01～0:03（コード101）');
    // The values are above both lanes, and below them is only the last time.
    expect(document.querySelector<HTMLElement>('[data-side]')?.style.bottom).toBe('');
    expect(course()).toContain('測定が途切れていた時間です。');
  });

  it('are not there if nothing was different', async () => {
    await open('/sites/1/history/day/2026-12-20');
    expect(lanes()).toEqual([]);
    expect(course()).not.toContain('異常');
    expect(course()).not.toContain('途切れていた');
  });

  it('have a place for the time without the grid', async () => {
    server.events.periods = [event('islanded', '2026-12-20T18:20', '2026-12-20T19:55')];
    await open('/sites/1/history/day/2026-12-20');
    expect(lanes()).toEqual(['自立']);
    expect(course()).toContain('自立運転：18:20～19:55');
  });

  it('are not there for a kind that only a newer server knows', async () => {
    const unknown = { ...event('fault', '2026-12-20T00:01', '2026-12-20T00:03'), kind: 'new' };
    server.events.periods = [unknown as Periods['periods'][number]];
    await open('/sites/1/history/day/2026-12-20');
    expect(lanes()).toEqual([]);
    expect(drawn).toHaveLength(4);
    expect(notices()).toEqual([]);
  });

  it('are below the bars of a month', async () => {
    server.items = (start) =>
      start === '2026-11-04T15:00:00.000Z' ? { faulty: 5, fault_code: 205, restrained: 60 } : {};
    server.events.periods = [event('mode', '2026-11-05T00:00', '2026-11-06T00:00')];
    server.events.truncated = ['mode'];
    await open('/sites/1/history/month/2026-11-10');
    expect(lanes()).toEqual(['モード売電', '抑制', '異常']);
    expect(course()).toContain('異常：5日（コード205）');
    expect(course()).toContain('出力抑制：5日');
    expect(course()).toContain('新しいものだけを表示しています');
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'Home' });
    for (let day = 1; day < 5; day++) {
      fireEvent.keyDown(screen.getByRole('slider'), { key: 'ArrowRight' });
    }
    expect(value()).toMatch(/、出力抑制：1時間、異常：5分（コード205）$/);
  });

  it('say so if they cannot be fetched, and do not stop anything else', async () => {
    server.overrides.set('GET /api/v1/sites/1/periods', () => failure(503, 'unavailable'));
    await open('/sites/1/history/day/2026-12-20');
    await pass(MINUTE);
    expect(course()).toContain(
      '運転モード、出力抑制、異常、自立運転、測定の途切れを表示できません。',
    );
    expect(drawn).toHaveLength(4);
    expect(notices()).toEqual([]);
    server.overrides.clear();
    await pass(MINUTE);
    expect(course()).not.toContain('取得できません');
  });
});

describe('fetching', () => {
  const count = () => server.periods.length;

  it('goes on each minute as long as the period is not over', async () => {
    await open();
    expect(count()).toBe(4);
    await pass(14_000);
    expect(count()).toBe(4);
    server.energy = { ...KNOWN, pv_wh: 20_000 };
    await pass(2000);
    expect(count()).toBe(8);
    expect(totals()).toContain('発電20.0 kWh');
    expect(rows()[1]?.[1]).toBe('20.0');
    // The curves have nothing new, and are not drawn again.
    expect(drawn).toHaveLength(4);
    await press('週');
    await pass(MINUTE);
    expect(count()).toBe(16);
  });

  it('stops while nobody is looking, and goes on at once on return', async () => {
    await open();
    act(() => setVisibility('hidden'));
    await pass(20 * MINUTE);
    expect(count()).toBe(4);
    act(() => setVisibility('visible'));
    await pass(0);
    expect(count()).toBe(8);
  });

  it('happens once for a period that is over', async () => {
    await open('/sites/1/history/day/2026-12-01');
    await pass(3 * MINUTE);
    expect(count()).toBe(4);
    await press('前の日');
    await press('次の日');
    expect(count()).toBe(8);
    act(() => setVisibility('hidden'));
    await pass(20 * MINUTE);
    act(() => setVisibility('visible'));
    await pass(0);
    expect(count()).toBe(8);
  });

  it('happens again for some days, when readings can still arrive', async () => {
    await open('/sites/1/history/day/2026-12-20');
    await pass(4 * MINUTE);
    await press('前の日');
    await press('次の日');
    expect(count()).toBe(8);
    await pass(2 * MINUTE);
    server.energy = { ...KNOWN, pv_wh: 20_000 };
    await press('前の日');
    await press('次の日');
    expect(totals()).toContain('発電20.0 kWh');
  });

  it('says from when the values are if it does not work for 3 minutes', async () => {
    await open();
    server.overrides.set('GET /api/v1/sites/1/summary', () => failure(500, 'internal'));
    await pass(2 * MINUTE);
    expect(totals()).not.toContain('時点');
    await pass(2 * MINUTE);
    expect(totals()).toContain('12:00時点');
    expect(totals()).toContain('発電12.3 kWh');
    expect(screen.getByRole('region', { name: 'この日の合計' }).hasAttribute('data-stale')).toBe(
      true,
    );
    expect(course()).not.toContain('時点');
  });

  const fail = () => {
    for (const what of ['power', 'summary', 'energy']) {
      server.overrides.set(`GET /api/v1/sites/1/${what}`, () => failure(503, 'unavailable'));
    }
  };

  it('does not take a lost connection for readings that are missing', async () => {
    await open('/sites/1/history/day/2026-12-24');
    fail();
    await pass(75 * MINUTE);
    expect(totals()).toContain('12:00時点');
    expect(totals()).not.toContain('途切れた');
    expect(screen.queryByText(/^＊1/)).toBeNull();
    await pass(12 * 60 * MINUTE);
    expect(totals()).toContain('12:00時点');
    expect(totals()).not.toContain('途切れた');
    // So many minutes take seconds, and more than the usual limit on a busy computer.
  }, 30_000);

  it('says of which day old values of a week are', async () => {
    await open('/sites/1/history/week');
    fail();
    await pass(5 * MINUTE);
    for (const name of ['この週の合計', '推移', '1日ごとの電力量']) {
      expect(section(name)).toContain('12月24日（木） 12:00時点');
    }
    expect(totals()).not.toContain('途切れた');
  });

  it('does not say that readings are missing when somebody returns', async () => {
    await open();
    act(() => setVisibility('hidden'));
    await pass(60 * MINUTE);
    fail();
    act(() => setVisibility('visible'));
    await pass(0);
    expect(totals()).toContain('12:00時点');
    expect(totals()).not.toContain('途切れた');
    // The hour is over by now, but what is shown of it is not all.
    expect(rows().at(-1)?.[0]).toBe('12時途中');
  });

  it('is separate for each home, and for each length of time', async () => {
    // The week begins with this Monday as well.
    await open('/sites/1/history/day/2026-12-07');
    await press('週');
    expect(server.periods.slice(4).sort()).toEqual([
      'energy 2026-12-07 2026-12-14 day',
      'periods 2026-12-07 2026-12-14',
      'power 2026-12-07 2026-12-14',
      'summary 2026-12-07 2026-12-14',
    ]);
    server.energy = { ...KNOWN, pv_wh: 5000 };
    server.extent = { first_day: '2026-12-07', last_day: '2026-12-24' };
    fireEvent.click(homeLink('実家'));
    await pass(0);
    for (const what of ['power', 'summary', 'energy', 'extent']) {
      expect(server.count(`GET /api/v1/sites/2/${what}`)).toBe(1);
    }
    expect(totals()).toContain('発電5.0 kWh');
    expect(isOff('前の週')).toBe(true);
  });
});

describe('changing the period', () => {
  const ALL = ['power', 'summary', 'energy'] as const;
  /** Answers that come when the test wants. */
  const delay = () => {
    const answers = ALL.map((what) => {
      const answer = later();
      server.overrides.set(`GET /api/v1/sites/1/${what}`, answer.wait);
      return answer;
    });
    return async () => {
      const day = powerOf('2026-12-19');
      const energy = { ...KNOWN, start: day.start, end: day.end, pv_wh: 7000 };
      const [power, summary, items] = answers;
      power?.answer(json({ ...day, ...POWER }));
      summary?.answer(json({ energy, is_partial: false }));
      items?.answer(json({ items: [energy] }));
      await pass(0);
    };
  };

  it('happens all at once when the answers come quickly', async () => {
    await open('/sites/1/history/day/2026-12-20');
    const answer = delay();
    act(() => button('前の日').click());
    await pass(HOLD_MS / 2);
    expect(address()).toContain('2026-12-19');
    // Still the day before, with its own title.
    expect(title()).toBe('2026年12月20日（日）');
    expect(totals()).toContain('発電12.3 kWh');
    await answer();
    expect(title()).toBe('2026年12月19日（土）');
    expect(totals()).toContain('発電7.0 kWh');
  });

  it('never shows old numbers under the new date', async () => {
    await open('/sites/1/history/day/2026-12-20');
    const answer = delay();
    act(() => button('前の日').click());
    await pass(HOLD_MS + 50);
    expect(title()).toBe('2026年12月19日（土）');
    expect(totals()).toContain('発電－');
    expect(totals()).toContain('自給率 －');
    expect(screen.queryByRole('table')).toBeNull();
    // The curves stay as a mere picture.
    expect(screen.queryByRole('slider')).toBeNull();
    expect(document.querySelector('[inert] [role=slider]')).not.toBeNull();
    expect(drawn).toHaveLength(4);
    await answer();
    expect(totals()).toContain('発電7.0 kWh');
    expect(document.querySelector('[inert]')).toBeNull();
  });

  it('shows what is there when it takes long, without waiting for the rest', async () => {
    await open('/sites/1/history/day/2026-12-20');
    const answer = later();
    server.overrides.set('GET /api/v1/sites/1/power', answer.wait);
    const summary = later();
    server.overrides.set('GET /api/v1/sites/1/summary', summary.wait);
    act(() => button('前の日').click());
    await pass(HOLD_MS + 50);
    expect(totals()).toContain('発電－');
    summary.answer(json({ energy: { ...KNOWN, ...powerOf('2026-12-19') }, is_partial: false }));
    await pass(0);
    expect(totals()).toContain('発電12.3 kWh');
    expect(document.querySelector('[inert]')).not.toBeNull();
  });

  it('shows the last one if somebody goes on before the answers are there', async () => {
    await open('/sites/1/history/day/2026-12-20');
    delay();
    act(() => button('前の日').click());
    await pass(HOLD_MS / 4);
    act(() => button('前の日').click());
    await pass(HOLD_MS);
    expect(title()).toBe('2026年12月18日（金）');
    expect(totals()).toContain('発電－');
  });

  it('waits as long for each, however soon the next one is chosen', async () => {
    await open('/sites/1/history/day/2026-12-20');
    const answer = delay();
    act(() => button('前の日').click());
    await pass(HOLD_MS / 2);
    await answer();
    delay();
    act(() => button('前の日').click());
    await pass(HOLD_MS / 2);
    // By now, the time that began with the first one would be over.
    expect(title()).toBe('2026年12月19日（土）');
    await pass(HOLD_MS / 2);
    expect(title()).toBe('2026年12月18日（金）');
  });

  it('does not leave the curves of one home under the name of another', async () => {
    await open('/sites/1/history/day/2026-12-20');
    server.overrides.set('GET /api/v1/sites/2/power', later().wait);
    fireEvent.click(homeLink('実家'));
    await pass(HOLD_MS + 50);
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('実家の履歴');
    expect(document.querySelector('[role=slider]')).toBeNull();
  });

  it('does not leave the curves of a day under a week', async () => {
    await open('/sites/1/history/day/2026-12-20');
    delay();
    act(() => button('週').click());
    await pass(HOLD_MS + 50);
    expect(document.querySelector('[role=slider]')).toBeNull();
  });
});

describe('when something fails', () => {
  it('shows the rest, and tries again each minute', async () => {
    server.overrides.set('GET /api/v1/sites/1/summary', () => failure(500, 'internal'));
    await open('/sites/1/history/day/2026-12-01');
    expect(totals()).toContain('合計を取得できません');
    expect(value()).toContain('発電 2.00 kW');
    expect(rows()).toHaveLength(25);
    expect(notices()).toEqual([]);
    server.overrides.clear();
    server.overrides.set('GET /api/v1/sites/1/power', () => failure(500, 'internal'));
    await pass(MINUTE);
    expect(totals()).toContain('発電12.3 kWh');
    expect(totals()).not.toContain('取得できません');
    // What is there is not asked for again.
    expect(server.periods.filter((period) => period.startsWith('power'))).toHaveLength(1);
  });

  it('says of curves and rows as well that they are missing', async () => {
    server.overrides.set('GET /api/v1/sites/1/power', () => failure(500, 'internal'));
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await open('/sites/1/history/day/2026-12-01');
    expect(course()).toContain('推移を取得できません');
    expect(section('1時間ごとの電力量')).toContain('表を取得できません');
    expect(totals()).toContain('発電12.3 kWh');
  });

  it('says that the server is missing, and goes on until it is back', async () => {
    for (const what of ['power', 'summary', 'energy', 'extent']) {
      server.overrides.set(`GET /api/v1/sites/1/${what}`, () => failure(503, 'unavailable'));
    }
    await open('/sites/1/history/day/2026-12-01');
    // One failure alone is not worth mentioning.
    expect(notices()).toEqual([]);
    await pass(3000);
    expect(notices()[0]).toContain('履歴を取得できません');
    const before = server.periods.length;
    act(() => setVisibility('hidden'));
    await pass(5 * MINUTE);
    expect(server.periods.length).toBeLessThanOrEqual(before + 3);
    act(() => setVisibility('visible'));
    server.overrides.clear();
    await pass(11_000);
    expect(notices()).toEqual([]);
    expect(totals()).toContain('発電12.3 kWh');
  });

  it('leaves the home if it is not shared any more', async () => {
    await open();
    server.users.alice = { password: '', sites: [] };
    await pass(MINUTE);
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('住まいが見つかりません');
    // Only whether there is a home by now is still asked.
    const others = () => server.requests.filter((name) => name !== 'GET /api/v1/sites');
    const count = others().length;
    await pass(5 * MINUTE);
    expect(others()).toHaveLength(count);
  });
});
