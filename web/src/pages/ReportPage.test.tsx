import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EnergyItem } from '../api/client';
import { heading, openApp } from '../test/app';
import { FakeEventSource, STATE } from '../test/eventSource';
import { FakeServer, failure, HOME, PARENTS } from '../test/server';

vi.mock('../charts/BarChart', () => ({ default: () => null }));
vi.mock('../charts/LineChart', () => ({ default: () => null }));

// Loading them takes real time.
beforeAll(async () => {
  await Promise.all([import('./ReportPage'), import('./HistoryPage')]);
});

let server: FakeServer;
let isWide: boolean;
let isInstalled: boolean;
const NOON = Date.parse('2026-12-24T03:00:00Z');
const NOVEMBER = '/sites/1/history/report/2026-11';
const YEAR = '/sites/1/history/report/2025';

const MINUTES: Record<string, number> = { hour: 60, day: 1440, month: 43_200, year: 525_600 };
const KNOWN: Partial<EnergyItem> = {
  ...{ pv_wh: 10_000, house_wh: 8000, bought_wh: 2000, sold_wh: 1000 },
  ...{ charged_wh: 3000, discharged_wh: 2700, has_data: true, health_last: 95 },
  discharge_capacity_wh: 9500,
};
const setNow = (time: string) => {
  server.now = () => Date.parse(time);
};

beforeEach(() => {
  vi.stubGlobal('EventSource', FakeEventSource);
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  isWide = true;
  isInstalled = false;
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query.includes('standalone')
      ? isInstalled
      : isWide && query.includes('min-width') && !query.includes('min-height'),
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  server = new FakeServer();
  server.user = 'alice';
  server.now = () => NOON;
  server.energy = { ...KNOWN, samples: 43_200 };
  server.items = (_, unit) => ({ samples: MINUTES[unit] ?? 0 });
  server.summary = { expected_samples: 43_200, soc_min: 10, empty_minutes: 4320 };
});
afterEach(() => vi.restoreAllMocks());

const text = (element: Element) => element.textContent?.replace(/\s+/g, ' ') ?? '';
const region = (name: string) => screen.findByRole('region', { name });
const titles = () =>
  within(screen.getByRole('main'))
    .getAllByRole('heading', { level: 2 })
    .map((title) => text(title).replace('＊', ''));
const linkTo = (element: HTMLElement, name: string | RegExp) =>
  within(element).getByRole('link', { name }).getAttribute('href');
const button = (name: string) => screen.getByRole('button', { name });

describe('the report of a month', () => {
  it('begins with the conclusion, and has everything below it', async () => {
    openApp(NOVEMBER);
    await heading('2026年11月のレポート');
    expect(text(await region('まとめ'))).toContain('使った電気の75%を、買わずにまかないました。');
    const names = titles();
    expect(names).toEqual([
      ...['電力量', '発電と消費の内訳', '毎日の発電', 'この月のハイライト', 'この月の出来事'],
      ...['平均的な一日', '蓄電池'],
    ]);
    expect(screen.getByText(/測定できた時間は、この月の100%です。/)).toBeDefined();
    // The menu still says where one is.
    const marked = screen.getAllByRole('link', { name: '履歴', current: 'page' });
    expect(marked[0]?.getAttribute('href')).toBe('/sites/1/history');
  });

  it('has the days in a calendar, in which each says what its colour does', async () => {
    server.items = (start, unit) => ({
      samples: MINUTES[unit] ?? 0,
      ...(start === '2026-11-01T15:00:00.000Z' && { bought_wh: 0 }),
      ...(start === '2026-11-03T15:00:00.000Z' && { gap_from: '2026-11-02T03:00:00Z' }),
    });
    openApp(NOVEMBER);
    const calendar = await region('毎日の発電');
    expect(within(calendar).getAllByRole('columnheader').map(text).join('')).toBe('月火水木金土日');
    // The month begins on a Sunday.
    const [, first] = within(calendar).getAllByRole('row');
    expect(
      within(first as HTMLElement)
        .getAllByRole('cell')
        .map(text),
    ).toEqual([...['', '', '', '', '', '', '110.0']]);
    expect(linkTo(calendar, '11月2日（月）、発電10.0 kWh、自給率90%以上。')).toBe(
      '/sites/1/history/day/2026-11-02',
    );
    expect(linkTo(calendar, '11月3日（火）、発電10.0 kWh。')).toBeTruthy();
    expect(
      linkTo(calendar, '11月4日（水）、発電10.0 kWh。測定が途切れていた間の分も含まれています。'),
    ).toBeTruthy();
  });

  it('leads from its records and events to the days', async () => {
    server.items = (start, unit) => ({
      samples: MINUTES[unit] ?? 0,
      ...(start === '2026-11-08T15:00:00.000Z' && { pv_wh: 25_000, faulty: 90 }),
    });
    server.summary = {
      ...server.summary,
      house_power_max: { at: '2026-11-15T09:30:00Z', power_w: 4650, step_s: 60 },
    };
    server.events = {
      periods: [
        {
          ...{ kind: 'fault', mode: null, code: 101 },
          ...{ start: '2026-11-09T00:00:00Z', end: '2026-11-09T01:30:00Z' },
        },
      ],
      truncated: [],
    };
    openApp(NOVEMBER);
    const records = await region('この月のハイライト');
    expect(text(records)).toContain('発電が最も多かった日25.0 kWh');
    expect(linkTo(records, '9日（月）')).toBe('/sites/1/history/day/2026-11-09');
    expect(linkTo(records, /^15日/)).toBe('/sites/1/history/day/2026-11-15');
    const events = await region('この月の出来事');
    await waitFor(() => expect(text(events)).toContain('異常（コード101）9日合計1時間30分'));
    expect(linkTo(events, '9日')).toBe('/sites/1/history/day/2026-11-09');
    expect(text(events)).toContain('出力抑制はありませんでした。');
  });

  it('says how many days have the same highest value if they are many, and not as if it were a date', async () => {
    openApp(NOVEMBER);
    const records = await region('この月のハイライト');
    expect(text(records)).toContain('発電が最も多かった日10.0 kWh計30日');
    expect(text(records)).toContain('自給率90%以上の日数0日30日のうち');
  });

  it('lists the times without readings that the server names, and their total', async () => {
    const missing = (start: string, end: string) =>
      ({ kind: 'missing', mode: null, code: null, start, end }) as const;
    // One minute is missing on each day.
    server.items = (_, unit) => ({ samples: (MINUTES[unit] ?? 0) - 1 });
    server.energy = { ...server.energy, samples: 43_170 };
    openApp(NOVEMBER);
    await waitFor(async () =>
      expect(text(await region('この月の出来事'))).toContain('ありませんでした'),
    );
    expect(text(await region('この月の出来事'))).not.toContain('測定の途切れ');
    cleanup();
    server.events = {
      periods: [
        missing('2026-11-08T20:00:00Z', '2026-11-08T21:10:00Z'),
        missing('2026-11-19T03:00:00Z', '2026-11-19T03:20:00Z'),
      ],
      truncated: [],
    };
    openApp(NOVEMBER);
    const events = await region('この月の出来事');
    await waitFor(() => expect(text(events)).toContain('測定の途切れ9日19日合計1時間30分'));
    cleanup();
    // The older ones are not among them, and nor would they be in the total.
    server.events = { ...server.events, truncated: ['missing'] };
    openApp(NOVEMBER);
    const some = await region('この月の出来事');
    await waitFor(() => expect(text(some)).toContain('測定の途切れ9日19日'));
    expect(text(some)).not.toContain('合計');
  });

  it('says how often a full battery that was', async () => {
    server.totals = () => ({ discharged_wh: 180_700 });
    openApp(NOVEMBER);
    const battery = await region('蓄電池');
    expect(text(battery)).toContain('放電した量180.7 kWh満充電の約19回分');
    expect(text(battery)).toContain('空だった時間72時間測定できた時間の10%');
    await waitFor(() => expect(text(battery)).toContain('放電可能容量9.5 kWh前年 9.5 kWh'));
  });

  it('does without the capacity of the battery', async () => {
    server.energy = { ...server.energy, discharge_capacity_wh: null, health_last: null };
    openApp(NOVEMBER);
    const battery = text(await region('蓄電池'));
    expect(battery).toContain('放電した量2.7 kWh空だった時間');
    expect(battery).toContain('放電可能容量－電池の健康度－');
  });

  it('has the state of a year ago only if it is of the same battery', async () => {
    server.items = (start, unit) => ({
      samples: MINUTES[unit] ?? 0,
      device_replaced: start === '2026-04-30T15:00:00.000Z' && unit === 'month',
    });
    openApp(NOVEMBER);
    const battery = await region('蓄電池');
    await waitFor(() =>
      expect(text(battery)).toContain('機器を交換したため、前年の値は表示していません。'),
    );
    expect(text(battery)).not.toContain('前年 9.5');
  });

  it('compares with the month before and a year ago, if there was anything', async () => {
    const heads = async () =>
      within(await region('電力量'))
        .getAllByRole('columnheader')
        .map(text);
    openApp(NOVEMBER);
    await waitFor(async () => expect(await heads()).toEqual(['11月', '前月', '前年の11月']));
    cleanup();
    const before = server.periods.length;
    const asked = () => server.periods.slice(before);
    server.extent = { first_day: '2026-10-01', last_day: '2026-12-24' };
    openApp(NOVEMBER);
    await waitFor(async () => expect(await heads()).toEqual(['11月', '前月']));
    expect(asked()).not.toContain('energy 2025-11-01 2025-12-01 day');
  });

  it('says from when on it is if the home began within it', async () => {
    server.extent = { first_day: '2026-11-24', last_day: '2026-12-24' };
    server.items = (start, unit) =>
      start < '2026-11-23T15' && unit !== 'month'
        ? { ...energyNone }
        : { samples: MINUTES[unit] ?? 0 };
    openApp(NOVEMBER);
    expect(text(await region('まとめ'))).toContain('11月24日（火）からの消費');
    const calendar = await region('毎日の発電');
    expect(within(calendar).getAllByRole('link')).toHaveLength(7);
    expect(screen.getByText(/測定を始めた11月24日（火）以降の/)).toBeDefined();
    expect(button('前の月のレポート').getAttribute('aria-disabled')).toBe('true');
  });

  it('says in the first days after it that it can still change', async () => {
    setNow('2026-12-08T03:00:00Z');
    openApp(NOVEMBER);
    const late = /測定値が遅れて届くことがあるため、12月8日（火）までは値が変わる場合があります。/;
    expect(await screen.findByText(late)).toBeDefined();
    cleanup();
    setNow('2026-12-09T03:00:00Z');
    openApp(NOVEMBER);
    await region('まとめ');
    expect(screen.queryByText(late)).toBeNull();
  });
});

const energyNone: Partial<EnergyItem> = {
  ...{ pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null },
  ...{ charged_wh: null, discharged_wh: null, has_data: false, samples: 0 },
};

describe('the report of a year', () => {
  it('has its months, which lead to their reports, and no calendar', async () => {
    openApp(YEAR);
    await heading('2025年のレポート');
    await region('まとめ');
    const names = titles();
    expect(names).toEqual([
      ...[
        '電力量',
        '発電と消費の内訳',
        '毎月の発電と消費',
        'この年のハイライト',
        'この年の出来事',
        '蓄電池',
      ],
    ]);
    const months = await region('毎月の発電と消費');
    expect(within(months).getAllByRole('link')).toHaveLength(12);
    expect(linkTo(months, '2025年3月のレポートを表示')).toBe('/sites/1/history/report/2025-03');
    const [, january] = within(months).getAllByRole('row');
    expect(text(january as HTMLElement)).toBe('1月10.0 kWh8.0 kWh75%');
    // Which also has the times of the day.
    const about = screen.getByText(/の「詳しく」に、時間帯ごとの電力量があります。/);
    expect(linkTo(about, 'この年の履歴')).toBe('/sites/1/history/year/2025-01-01');
  });

  it('has the best and the worst months', async () => {
    server.items = (start, unit) => ({
      samples: MINUTES[unit] ?? 0,
      ...(unit === 'month' && start === '2025-04-30T15:00:00.000Z' && { bought_wh: 400 }),
      ...(unit === 'month' && start === '2025-08-31T15:00:00.000Z' && { bought_wh: 6000 }),
    });
    openApp(YEAR);
    const records = await region('この年のハイライト');
    expect(text(records)).toContain('買電が最も多かった月6.0 kWh9月');
    expect(text(records)).toContain('自給率が最も高かった月95%5月');
    expect(text(records)).toContain('自給率が最も低かった月25%9月');
  });

  it('has no share of 100% beside a conclusion of less', async () => {
    server.energy = { ...server.energy, bought_wh: 60 };
    openApp(YEAR);
    expect(text(await region('まとめ'))).toContain('使った電気の99%以上を');
    const months = await region('毎月の発電と消費');
    const [, january] = within(months).getAllByRole('row');
    expect(text(january as HTMLElement)).toBe('1月10.0 kWh8.0 kWh99%以上');
    // The unit is above the numbers.
    expect(text(months)).toContain('自給率（%）99以上');
    expect(text(await region('この年のハイライト'))).toContain('自給率が最も高かった月99%以上');
  });

  it('has the course of the battery only if it has changed', async () => {
    openApp(YEAR);
    expect(text(await region('蓄電池'))).not.toContain('推移');
    cleanup();
    server.items = (start, unit) => ({
      samples: MINUTES[unit] ?? 0,
      health_last: start < '2025-06-01' ? 97 : 95,
    });
    openApp(YEAR);
    const battery = text(await region('蓄電池'));
    expect(battery).toContain('1月は97%、12月は95%でした。');
    expect(battery).not.toContain('放電可能容量の推移');
  });
});

describe('the ways', () => {
  it('lead to the report before and after, and to the history of the same time', async () => {
    const { path } = openApp('/sites/1/history/report/2026-10');
    await heading('2026年10月のレポート');
    fireEvent.click(button('次の月のレポート'));
    await heading('2026年11月のレポート');
    expect(path()).toBe(NOVEMBER);
    expect(button('次の月のレポート').getAttribute('aria-disabled')).toBe('true');
    fireEvent.click(button('次の月のレポート'));
    expect(path()).toBe(NOVEMBER);
    expect(screen.getByRole('link', { name: 'この月の履歴' }).getAttribute('href')).toBe(
      '/sites/1/history/month/2026-11-01',
    );
  });

  it('lead from the history, if the month or year is over and has data', async () => {
    const { go } = openApp('/sites/1/history/month/2026-11-05');
    const link = () => screen.queryByRole('link', { name: 'レポート' });
    await waitFor(() => expect(link()?.getAttribute('href')).toBe(NOVEMBER));
    act(() => go('/sites/1/history/year/2025-06-01'));
    await waitFor(() => expect(link()?.getAttribute('href')).toBe(YEAR));
    act(() => go('/sites/1/history/month/2026-12-05'));
    await waitFor(() => expect(link()).toBeNull());
    act(() => go('/sites/1/history/day/2026-11-05'));
    await screen.findAllByText('2026年11月5日（木）');
    expect(link()).toBeNull();
  });

  it('lead there on a phone as well', async () => {
    isWide = false;
    openApp('/sites/1/history/month/2026-11-05');
    const link = await screen.findByRole('link', { name: 'この月のレポート' });
    expect(link.getAttribute('href')).toBe(NOVEMBER);
  });

  it('do not lead from a month without data', async () => {
    server.energy = {};
    openApp('/sites/1/history/month/2026-11-05');
    await heading('自宅の履歴');
    await waitFor(() => expect(server.count('GET /api/v1/sites/1/summary')).toBeGreaterThan(0));
    await screen.findAllByText('2026年11月');
    expect(screen.queryByRole('link', { name: 'レポート' })).toBeNull();
  });

  it('keep the report when the home is changed', async () => {
    const { path } = openApp(NOVEMBER);
    await heading('2026年11月のレポート');
    const other = screen
      .getAllByRole<HTMLAnchorElement>('link', { hidden: true })
      .find((link) => link.getAttribute('href') === '/sites/2/history/report/2026-11');
    fireEvent.click(other as HTMLAnchorElement);
    await waitFor(() => expect(path()).toBe('/sites/2/history/report/2026-11'));
    await heading('2026年11月のレポート');
    expect(HOME.role).not.toBe(PARENTS.role);
  });
});

describe('the line on 「現在」', () => {
  const open = async () => {
    openApp('/sites/1');
    await heading('自宅');
    await waitFor(() => expect(FakeEventSource.last).toBeDefined());
    act(() => FakeEventSource.last.send('state', STATE));
  };
  const lines = () => screen.queryAllByRole('link', { name: /のレポートができました$/ }).map(text);

  it('is there in the first week of a month, and in January also for the year', async () => {
    setNow('2026-12-02T03:00:00Z');
    await open();
    await waitFor(() => expect(lines()).toEqual(['11月のレポートができました']));
    cleanup();
    setNow('2027-01-02T03:00:00Z');
    await open();
    await waitFor(() =>
      expect(lines()).toEqual(['12月のレポートができました', '2026年のレポートができました']),
    );
    const [month] = screen.getAllByRole('link', { name: /のレポートができました$/ });
    expect(month?.getAttribute('href')).toBe('/sites/1/history/report/2026-12');
  });

  it('is not there later, and not without data', async () => {
    await open();
    await waitFor(() => expect(server.dates.energy).toContain('2026-12-24'));
    expect(lines()).toEqual([]);
    cleanup();
    setNow('2026-12-02T03:00:00Z');
    server.energy = {};
    await open();
    await waitFor(() => expect(server.periods).toContain('energy 2026-11-01 2026-12-01 month'));
    expect(lines()).toEqual([]);
  });
});

describe('printing', () => {
  it('is done by the browser', async () => {
    const print = vi.fn();
    vi.stubGlobal('print', print);
    openApp(NOVEMBER);
    fireEvent.click(await screen.findByRole('button', { name: '印刷・PDF' }));
    expect(print).toHaveBeenCalledOnce();
  });

  it('is not offered by an app on the home screen of an iPhone, where it does nothing', async () => {
    vi.stubGlobal('print', vi.fn());
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(
      'Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15',
    );
    openApp(NOVEMBER);
    await screen.findByRole('button', { name: '印刷・PDF' });
    cleanup();
    isInstalled = true;
    openApp(NOVEMBER);
    await heading('2026年11月のレポート');
    expect(screen.queryByRole('button', { name: '印刷・PDF' })).toBeNull();
  });
});

describe('there is no report', () => {
  const at = async (address: string, title: string) => {
    openApp(`/sites/1/history/report/${address}`);
    await heading(title);
    return text(screen.getByRole('main'));
  };
  const action = (name: string) => screen.getByRole('link', { name }).getAttribute('href');

  it('at an address that means nothing', async () => {
    await at('2026-13', 'このレポートは表示できません');
    expect(action('履歴を表示')).toBe('/sites/1/history/month');
  });

  it('as long as the time is not over', async () => {
    const page = await at('2026-12', 'この月のレポートはまだありません');
    expect(page).toContain('12月が終わると表示されます。');
    expect(action('2026年11月のレポートを表示')).toBe(NOVEMBER);
    cleanup();
    expect(await at('2027', 'この年はまだ始まっていません')).toContain('2027年が終わると');
    expect(action('2025年のレポートを表示')).toBe(YEAR);
    cleanup();
    // Of another year, the month alone would be the wrong one.
    expect(await at('2030-01', 'この月はまだ始まっていません')).toContain('2030年1月が終わると');
  });

  it('before the first record', async () => {
    const page = await at('2021-11', 'この月の記録はありません');
    expect(page).toContain('記録は2021年12月25日（土）に始まりました。');
    expect(action('最初のレポートを表示')).toBe('/sites/1/history/report/2021-12');
    cleanup();
    server.extent = { first_day: null, last_day: null };
    await at('2026-11', 'まだ記録がありません');
    expect(action('「現在」を開く')).toBe('/sites/1');
  });

  it('if nothing was measured', async () => {
    server.energy = {};
    await at('2026-11', 'この月のレポートはありません');
    expect(action('履歴を表示')).toBe('/sites/1/history/month/2026-11-01');
  });

  it.each([
    [500, 'internal', '自動でもう一度試します。'],
    [503, 'unavailable', 'つながると自動で表示します。'],
  ])('while the server answers with %i, which is said', async (status, code, advice) => {
    server.overrides.set('GET /api/v1/sites/1/summary', () => failure(status, code));
    openApp(NOVEMBER);
    await heading('2026年11月のレポート');
    // A single failure can be over in a second, so nothing is said about that.
    await screen.findByText('レポートを取得できません', {}, { timeout: 4000 });
    expect(text(screen.getByRole('main'))).toContain(advice);
    expect(screen.queryByRole('region', { name: 'まとめ' })).toBeNull();
  });
});
