import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { LiveState, Reading } from '../api/client';
import type { Lines } from '../charts/option';
import { SETTLE_MS } from '../live/connection';
import { SessionStore } from '../session/store';
import { zoomTo } from '../test/drag';
import { FakeEventSource, reading, STATE } from '../test/eventSource';
import { setVisibility } from '../test/page';
import { energyOf, FakeServer, failure, HOME, json, later, PARENTS } from '../test/server';

// jsdom has no canvas. What a chart gets is all that is looked at here.
const { drawn, chart } = vi.hoisted(() => ({ drawn: [] as Lines[], chart: { isBroken: false } }));
vi.mock('../charts/LineChart', async () => {
  const { memo } = await import('react');
  return {
    default: memo((lines: Lines) => {
      if (chart.isBroken) throw new Error('no chart');
      drawn.push(lines);
      return null;
    }),
  };
});

let server: FakeServer;
/** Noon in Japan. */
const NOON = Date.parse('2026-12-24T03:00:00Z');

// Loading it takes real time, for which the tests do not wait.
beforeAll(() => import('../charts/LineChart'));

beforeEach(() => {
  vi.useFakeTimers({ now: NOON, shouldAdvanceTime: false });
  drawn.length = 0;
  chart.isBroken = false;
  // A phone. What there is on larger screens is in largeScreen.test.tsx.
  vi.stubGlobal('matchMedia', () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  server = new FakeServer();
  server.user = 'alice';
});

/** Lets time pass. Answers arrive in several steps, each of which takes a moment. */
async function pass(ms: number) {
  await act(() => vi.advanceTimersByTimeAsync(ms));
  for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(1));
}

let store: SessionStore;

async function open(path = '/sites/1') {
  store = new SessionStore();
  render(
    <MemoryRouter initialEntries={[path]}>
      <App store={store} />
    </MemoryRouter>,
  );
  await pass(0);
  screen.getByRole('heading', { level: 1 });
}

const send = (event: 'state' | 'reading' | 'ping', data?: unknown) =>
  act(() => FakeEventSource.last.send(event, data));
const sendReading = (change: Partial<Reading> = {}) =>
  send('reading', reading({ ts: new Date(Date.now() - 1000).toISOString(), ...change }));
const sendCollector = (change: Partial<LiveState['collector']>) =>
  send('state', { ...STATE, collector: { ...STATE.collector, ...change } });

/** The first thing that the server says. Only then is anything fetched. */
async function openConnected(path?: string) {
  await open(path);
  send('state', STATE);
  await pass(0);
}

/** The server says something, as it does every 15 seconds. */
async function passConnected(ms: number) {
  for (let left = ms; left > 0; left -= 9000) {
    send('ping');
    await pass(Math.min(left, 9000));
  }
}

/** Until it is clear that there is no reading that belongs to the state. */
const settle = () => pass(SETTLE_MS);

/** Text of the element that belongs to a heading, without its line breaks. */
const section = (name: string) =>
  screen.getByRole('region', { name }).textContent?.replace(/\s+/g, ' ') ?? '';
const flow = () => section('電力の流れ');
const battery = () => section('蓄電池');
const totals = () => section('今日の合計');
/** What screen readers are told, without what is empty. */
const notices = () =>
  screen
    .getAllByRole('status')
    .map((status) => status.textContent)
    .filter(Boolean);
/** The time beside the name of the home. */
const lastUpdate = (time: string) => screen.getByText(new RegExp(`^最終更新\\s*${time}$`));
/** The band or the strip with this title: its colour. */
const kindOf = (title: RegExp) =>
  /warning|fault|info/.exec(
    screen.getByText(title).closest('[role=status]')?.parentElement?.parentElement?.className ?? '',
  )?.[0];
/** The flow and the battery, which must not differ in that. */
const isDimmed = () => {
  const flow = screen.getByRole('region', { name: '電力の流れ' }).querySelector('[data-stale]');
  const battery = screen.getByRole('region', { name: '蓄電池' }).hasAttribute('data-stale');
  expect(battery).toBe(flow !== null);
  return battery;
};
const moving = () =>
  [...document.querySelectorAll('[data-moving]')].map((line) => line.getAttribute('data-arrow'));

describe('the flow', () => {
  it('shows every value with its name and direction', async () => {
    await open();
    send('state', { ...STATE, estimate: { kind: 'full', minutes: 120 } });
    sendReading({
      schedule: {
        charge_start: '01:00',
        charge_stop: '01:01',
        discharge_start: '01:02',
        discharge_stop: '00:50',
      },
    });
    const text = flow();
    for (const part of [
      '太陽光 3.21 kW',
      '買電 0.50 kW',
      '消費 1.23 kW',
      '充電 2.48 kW',
      'グリーンモード充電 1:00～1:01放電 1:02～0:50',
    ]) {
      expect(text).toContain(part);
    }
    expect(battery()).toBe(
      '蓄電池充電中約2時間で満充電残量 56%6.0 / 13.0 kWh、13.0 kWhのうち6.0 kWh',
    );
    expect(text).not.toContain('出力抑制中');
    // The sun and the grid towards the house, and from there to the battery.
    expect(moving()).toEqual(['down', 'right', 'down']);
    expect(screen.getByText('リアルタイム')).toBeDefined();
    expect(screen.getByText('最終更新 11:59:59')).toBeDefined();
    expect(isDimmed()).toBe(false);
    expect(notices()).toEqual([]);
  });

  it('turns the arrows with the direction', async () => {
    await open();
    sendReading({ grid_power_w: 800, battery_power_w: -300 });
    expect(flow()).toContain('売電 0.80 kW');
    expect(flow()).toContain('放電 0.30 kW');
    expect(moving()).toEqual(['down', 'left', 'up']);
  });

  it('stands still when nothing flows', async () => {
    await open();
    sendReading({ pv_power_w: 0, house_power_w: 4, grid_power_w: -4, battery_power_w: 0 });
    expect(flow()).toContain('系統 0.00 kW');
    expect(flow()).toContain('蓄電池 0.00 kW');
    expect(flow()).not.toContain('-');
    expect(moving()).toEqual([]);
    expect(document.querySelectorAll('[data-arrow="none"]')).toHaveLength(3);
  });

  it('shows what is not known as such', async () => {
    await open();
    sendReading({
      pv_power_w: null,
      grid_power_w: null,
      house_power_w: null,
      battery_power_w: null,
      soc_percent: null,
      operating_state: null,
      operation_mode: null,
      output_restrained: null,
      fault: null,
    });
    for (const name of ['太陽光', '系統', '消費', '蓄電池']) {
      expect(flow()).toContain(`${name} －`);
    }
    expect(flow()).not.toContain('kW');
    expect(battery()).toMatch(/^蓄電池残量 －/);
    expect(flow()).not.toContain('モード');
    // The lines, and the bar of the battery.
    expect(document.querySelectorAll('[class*=_line_][data-unknown]')).toHaveLength(3);
    expect(document.querySelectorAll('[class*=_level_][data-unknown]')).toHaveLength(1);
    expect(notices()).toEqual([]);
  });

  it('says for screen readers what the energy in the battery is a part of', async () => {
    await open();
    sendReading({ soc_percent: 60, dischargeable_wh: 7700 });
    const spoken = screen.getByText(/^残量/).closest('p')?.cloneNode(true) as HTMLElement;
    for (const hidden of spoken.querySelectorAll('[aria-hidden]')) hidden.remove();
    expect(spoken.textContent).toBe('残量 60%、13.0 kWhのうち7.7 kWh');
    // Live numbers would be read out each second.
    expect(screen.getByText('7.7 / 13.0 kWh').closest('[aria-live], [role=status]')).toBeNull();
  });

  it('has only the percentage if the energy or the capacity is not known', async () => {
    await open();
    for (const change of [
      { dischargeable_wh: null },
      { discharge_capacity_wh: null },
      { dischargeable_wh: 0, discharge_capacity_wh: 0 },
    ]) {
      sendReading({ soc_percent: 60, ...change });
      expect(battery()).toBe('蓄電池充電中残量 60%');
    }
  });

  it('fills the battery as far as it is charged', async () => {
    await open();
    const level = () => document.querySelector<HTMLElement>('[style*="scaleX"]')?.style.transform;
    sendReading({ soc_percent: 56 });
    expect(level()).toBe('scaleX(0.56)');
    sendReading({ soc_percent: 100 });
    expect(level()).toBe('scaleX(1)');
  });

  it('shows no less than nothing for the house', async () => {
    await open();
    sendReading({ house_power_w: -30 });
    expect(flow()).toContain('消費 0.00 kW');
    expect(document.querySelector('[data-place="house"]')?.hasAttribute('data-idle')).toBe(true);
  });

  it('marks a restrained output', async () => {
    await open();
    sendReading({ output_restrained: true });
    expect(flow()).toContain('出力抑制中');
  });
});

describe('values that are not those of the present', () => {
  const start = async () => {
    await open();
    send('state', { ...STATE, estimate: { kind: 'full', minutes: 120 } });
    sendReading();
  };
  const expectStale = (title: string) => {
    expect(notices()).toHaveLength(1);
    expect(notices()[0]).toContain(title);
    expect(kindOf(new RegExp(title.replace(/[()（）]/g, '.')))).toBe('warning');
    expect(isDimmed()).toBe(true);
    expect(moving()).toEqual([]);
    expect(battery()).toContain('残量 56%');
    expect(battery()).not.toContain('満充電');
    // The values themselves are still there, and their time.
    expect(flow()).toContain('太陽光 3.21 kW');
    expect(lastUpdate('11:59')).toBeDefined();
    expect(screen.queryByText('リアルタイム')).toBeNull();
    expect(screen.getByRole('heading', { level: 1, name: '自宅' })).toBeDefined();
  };

  it.each([
    [{ connection: 'offline' }, 'コレクターと通信できません'],
    [{ device: 'not_found' }, '蓄電システムが応答しません'],
    [{ device: 'other_device_found' }, '別の蓄電システムが見つかりました'],
  ] as const)('say why: %o', async (change, title) => {
    await start();
    sendCollector(change);
    expectStale(title);
    send('state', STATE);
    expect(notices()).toEqual([]);
    expect(isDimmed()).toBe(false);
  });

  it('are those without the server for 10 seconds', async () => {
    await start();
    // What the server said about the collector is not known to be true any more.
    sendCollector({ connection: 'offline' });
    act(() => FakeEventSource.last.break());
    await pass(9000);
    expect(notices()[0]).toContain('コレクター');
    await pass(2000);
    expectStale('サーバーに接続できません');
  });

  it('are those that are older than 3 minutes', async () => {
    await start();
    for (let i = 0; i < 17; i++) {
      await pass(10_000);
      send('ping');
    }
    expect(notices()).toEqual([]);
    await pass(12_000);
    expectStale('新しい測定値が届いていません');
  });

  it('have the date if they are not from today', async () => {
    await open();
    sendCollector({ connection: 'offline' });
    sendReading({ ts: '2026-12-23T12:04:00Z', age_s: 53_760 });
    expect(lastUpdate('12月23日 21:04')).toBeDefined();
  });

  it('have the date from midnight on, also without the server', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:58:30Z'));
    await openConnected();
    sendReading();
    server.overrides.set('GET /api/v1/sites/1/current', () => failure(503, 'unavailable'));
    act(() => FakeEventSource.last.refuse());
    await pass(15_000);
    expect(lastUpdate('23:58')).toBeDefined();
    await pass(90_000);
    expect(lastUpdate('12月24日 23:58')).toBeDefined();
  });

  it('have the date by the clock of the server', async () => {
    // The browser is a day behind.
    server.now = () => Date.now() + 86_400_000;
    await openConnected();
    sendCollector({ connection: 'offline' });
    sendReading({ ts: '2026-12-24T03:00:00Z', age_s: 86_400 });
    expect(lastUpdate('12月24日 12:00')).toBeDefined();
  });

  it('are announced once, and live numbers are not', async () => {
    await start();
    const observer = new MutationObserver(() => {});
    for (const status of screen.getAllByRole('status')) {
      observer.observe(status, { childList: true, subtree: true, characterData: true });
    }
    sendReading({ pv_power_w: 1000 });
    expect(observer.takeRecords()).toHaveLength(0);
    sendCollector({ connection: 'offline' });
    expect(observer.takeRecords()).not.toHaveLength(0);
    // One that was on its way changes the time that is shown, but nobody has to hear that.
    sendReading({ pv_power_w: 2000, ts: '2026-12-24T02:50:00Z' });
    expect(lastUpdate('11:50')).toBeDefined();
    expect(observer.takeRecords()).toHaveLength(0);
    observer.disconnect();
  });

  it('are not a reason for alarm when the user has just come back', async () => {
    await start();
    act(() => setVisibility('hidden'));
    await pass(3_600_000);
    act(() => setVisibility('visible'));
    expect(notices()).toEqual([]);
    expect(isDimmed()).toBe(true);
    expect(moving()).toEqual([]);
    // The reading comes a moment after the state, and the screen can be drawn in between.
    send('state', STATE);
    expect(notices()).toEqual([]);
    expect(isDimmed()).toBe(true);
    await pass(1000);
    expect(notices()).toEqual([]);
    sendReading();
    expect(isDimmed()).toBe(false);
    expect(notices()).toEqual([]);
  });

  it('are old if nothing newer comes when the user has come back', async () => {
    await start();
    act(() => setVisibility('hidden'));
    await pass(3_600_000);
    act(() => setVisibility('visible'));
    send('state', STATE);
    await settle();
    expectStale('新しい測定値が届いていません');
  });

  it.each([{ connection: 'offline' }, { device: 'not_found' }] as const)(
    'are not called old when what was missing has just come back: %o',
    async (change) => {
      await start();
      sendCollector(change);
      for (let i = 0; i < 20; i++) await passConnected(10_000);
      expect(notices()).toHaveLength(1);
      send('state', STATE);
      expect(notices()).toEqual([]);
      expect(isDimmed()).toBe(true);
      sendReading();
      expect(isDimmed()).toBe(false);
      await settle();
      expect(notices()).toEqual([]);
    },
  );
});

describe('while the collector is expected back', () => {
  const WAITING = 'コレクターの接続待ち';
  const waiting = () => screen.queryByText(WAITING);

  it('says so instead of 「リアルタイム」, without a band or an announcement', async () => {
    await openConnected();
    sendReading();
    expect(screen.getByText('リアルタイム')).toBeDefined();
    expect(waiting()).toBeNull();
    const observer = new MutationObserver(() => {});
    for (const status of screen.getAllByRole('status')) {
      observer.observe(status, { childList: true, subtree: true, characterData: true });
    }
    for (let i = 0; i < 3; i++) {
      sendCollector({ connection: 'connecting' });
      expect(waiting()?.closest('[role=status], [role=alert], [aria-live]')).toBeNull();
      expect(screen.queryByText('リアルタイム')).toBeNull();
      expect(isDimmed()).toBe(false);
      expect(flow()).toContain('太陽光 3.21 kW');
      send('state', STATE);
      expect(waiting()).toBeNull();
      expect(screen.getByText('リアルタイム')).toBeDefined();
    }
    expect(observer.takeRecords()).toHaveLength(0);
    observer.disconnect();
    expect(notices()).toEqual([]);
  });

  it('dims old values, says from when they are, and gives the alarm once it is not', async () => {
    await open();
    sendCollector({ connection: 'connecting' });
    sendReading({ ts: '2026-12-23T12:04:00Z', age_s: 53_760 });
    await settle();
    expect(notices()).toEqual([]);
    expect(waiting()).not.toBeNull();
    expect(isDimmed()).toBe(true);
    expect(moving()).toEqual([]);
    expect(screen.getByText('最終更新 12月23日 21:04')).toBeDefined();
    sendCollector({ connection: 'offline' });
    expect(notices()[0]).toContain('コレクターと通信できません');
    expect(waiting()).toBeNull();
  });

  it('does not know whether a fault is still there once the values are old', async () => {
    await open();
    sendCollector({ connection: 'connecting' });
    sendReading({ fault: true });
    expect(notices()[0]).toContain('機器に異常があります');
    sendReading({ fault: true, ts: '2026-12-24T02:50:00Z', age_s: 600 });
    expect(notices()).toHaveLength(1);
    expect(notices()[0]).toContain('機器に異常がありました（11:50時点）');
  });

  it('waits without any values, too', async () => {
    await open();
    sendCollector({ connection: 'connecting' });
    await settle();
    expect(notices()).toEqual([]);
    expect(waiting()).not.toBeNull();
    // It is not a home without a collector.
    expect(server.dates.energy).toHaveLength(1);
  });

  it('speaks only of the server while that is missing itself', async () => {
    await openConnected();
    sendCollector({ connection: 'connecting' });
    server.overrides.set('GET /api/v1/sites/1/current', () => failure(503, 'unavailable'));
    act(() => FakeEventSource.last.refuse());
    await pass(12_000);
    expect(notices()[0]).toContain('サーバーに接続できません');
    while (FakeEventSource.open.length === 0) await pass(1000);
    act(() => setVisibility('hidden'));
    act(() => setVisibility('visible'));
    expect(screen.getByText('接続しています…')).toBeDefined();
    expect(waiting()).toBeNull();
  });
});

describe('a fault', () => {
  it('is shown, and the values are still those of the present', async () => {
    await open();
    send('state', STATE);
    sendReading({ fault: true });
    expect(notices()).toHaveLength(1);
    expect(notices()[0]).toContain('機器に異常があります');
    expect(kindOf(/機器に異常/)).toBe('fault');
    expect(isDimmed()).toBe(false);
    expect(moving()).toHaveLength(3);
  });

  it('is shown beside the reason for old values', async () => {
    await open();
    sendReading({ fault: true });
    sendCollector({ connection: 'offline' });
    expect(notices().map((text) => text?.slice(0, 5))).toEqual(['コレクター', '機器に異常']);
    // Nobody knows whether it is still there.
    expect(notices()[1]).toContain('機器に異常がありました（11:59時点）');
    // What is wrong now comes first, and all of it after a touch.
    expect(kindOf(/コレクターと通信/)).toBe('warning');
    expect(screen.getByText('ほか1件')).toBeDefined();
    fireEvent.click(screen.getByRole('button', { name: 'お知らせを開く' }));
    const sheet = within(screen.getByRole('dialog', { name: 'お知らせ' }));
    expect(sheet.getByText(/機器に異常がありました/).closest('[class*=fault]')).not.toBeNull();
    expect(sheet.getByText('最後の測定：11:59')).toBeDefined();
    expect(sheet.getByRole('link', { name: '「コレクター」を開く' }).getAttribute('href')).toBe(
      '/sites/1/settings/collector',
    );
    // They have been said, and are not said again.
    expect(sheet.queryByRole('status')).toBeNull();
    send('state', STATE);
    expect(notices()).toHaveLength(1);
    expect(notices()[0]).toContain('機器に異常があります');
  });
});

describe('operation without the grid', () => {
  const ISLANDED: LiveState = { ...STATE, grid: 'islanded' };

  it('is said as long as it lasts, and never that there is a power cut', async () => {
    await open();
    send('state', STATE);
    sendReading();
    expect(notices()).toEqual([]);
    send('state', ISLANDED);
    expect(notices()).toEqual([
      '自立運転中です蓄電システムが、電力会社からの電気を使わずに動いています。停電などのときに、この運転になります。',
    ]);
    expect(kindOf(/自立運転中です/)).toBe('warning');
    expect(section('システム')).toContain('系統自立運転中');
    expect(isDimmed()).toBe(false);
    // Readings know nothing of it.
    sendReading();
    expect(notices()).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'お知らせを開く' }));
    // Nothing is left of it, also not of what had been opened.
    send('state', { ...STATE, grid: null });
    expect(notices()).toEqual([]);
    expect(screen.queryByRole('dialog', { name: 'お知らせ' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'お知らせを開く' })).toBeNull();
  });

  it('is in the past once the values are old', async () => {
    await open();
    send('state', ISLANDED);
    sendReading();
    send('state', { ...ISLANDED, collector: { ...STATE.collector, connection: 'offline' } });
    expect(notices()).toHaveLength(2);
    expect(notices()[1]).toContain('自立運転中でした（11:59時点）');
    expect(notices()[1]).toContain('動いていました。今の状態は分かりません。');
  });

  it('is not claimed for the present either while nobody knows why the values are old', async () => {
    await open();
    send('state', ISLANDED);
    // The state has just come, and a reading of the present may follow in a moment.
    sendReading({ ts: '2026-12-24T02:50:00Z', age_s: 600 });
    expect(notices()).toHaveLength(1);
    expect(notices()[0]).toContain('自立運転中でした（11:50時点）');
    sendReading();
    expect(notices()[0]).toContain('自立運転中です');
  });
});

describe('before the first reading', () => {
  it('has everything in its place while it is loading', async () => {
    await open();
    expect(notices()).toEqual([]);
    expect(screen.getByText('接続しています…')).toBeDefined();
    expect(flow()).toContain('太陽光 －');
    expect(totals()).toContain('発電－');
  });

  it('says that there is no collector yet, and what to do', async () => {
    await open();
    sendCollector({ connection: 'offline', last_seen_at: null });
    expect(notices()[0]).toContain(
      'まだ測定を始めていませんコレクター（住まいの中で蓄電システムの値を読み取るプログラム）を動かすと',
    );
    expect(kindOf(/まだ測定/)).toBe('info');
    expect(screen.queryByRole('region')).toBeNull();
    // There is nothing to fetch, now or later.
    await passConnected(120_000);
    expect(server.dates).toEqual({ power: [], energy: [] });
  });

  it('tells those who only look that it is up to the owner', async () => {
    await open(`/sites/${PARENTS.id}`);
    sendCollector({ connection: 'offline', last_seen_at: null });
    expect(notices()[0]).toContain('所有者が準備を終えると');
  });

  it('says that it waits for the first one', async () => {
    await open();
    send('state', STATE);
    // On most openings, it is there a moment later.
    expect(notices()).toEqual([]);
    await settle();
    expect(notices()[0]).toContain('最初の測定値を待っています');
    expect(kindOf(/最初の測定値/)).toBe('info');
    sendReading();
    expect(notices()).toEqual([]);
  });
});

describe('the totals and curves of today', () => {
  const requests = () => server.dates.power.length;

  beforeEach(() => {
    server.energy = { pv_wh: 12_340, house_wh: 10_000, bought_wh: 2_500, sold_wh: 80 };
    server.power = {
      pv_power_w: [0, 1500, null, -3],
      house_power_w: [500, 400, null, 2100],
      grid_power_w: [-500, 1100, null, 0],
      battery_power_w: [0, 0, null, -2100],
      soc_percent: [40, 41, null, 42],
      dischargeable_wh: [5200, 5330, null, 5460],
    };
  });

  it('are shown', async () => {
    await openConnected();
    expect(section('自給率')).toContain('今日 75%');
    expect(totals()).toMatch(/発電12\.3 kWh.*消費10\.0 kWh.*買電2\.5 kWh.*売電0\.1 kWh/);
    expect(totals()).not.toContain('＊');
    const [power, grid, charge] = drawn;
    expect(power?.series.map(({ values }) => values)).toEqual([
      [0, 1.5, null, 0],
      [0.5, 0.4, null, 2.1],
    ]);
    expect(grid?.series).toHaveLength(1);
    expect(grid?.series[0]).toMatchObject({
      ...{ color: '--grid', below: '--sold', values: [0.5, -1.1, null, 0] },
    });
    expect(section('今日の推移')).toContain('上が買電下が売電（kW）');
    expect(charge?.series[0]?.values).toEqual([40, 41, null, 42]);
    expect(new Set(drawn.map(({ ticks }) => ticks)).size).toBe(1);
    expect(drawn.map(({ stepMinutes }) => stepMinutes)).toEqual([1, 1, 1]);
    expect(section('今日の推移')).toContain('発電は最大1.50 kW（0:01）。');
    const slider = screen.getByRole('slider', { name: '時刻ごとの値' });
    expect(slider.getAttribute('aria-valuetext')).toBe(
      '0:03、発電 0.00 kW、消費 2.10 kW、系統 0.00 kW、放電 2.10 kW、残量 42%（5.5 kWh）',
    );
  });

  it('leave a short charge from the grid out of the scale, and write its value', async () => {
    server.power = {
      ...server.power,
      ...{ pv_power_w: [0, 0, 0], house_power_w: [200, 200, 200], soc_percent: [40, 41, 41] },
      ...{ grid_power_w: [0, -3200, 0], battery_power_w: [-200, 3000, -200] },
    };
    await openConnected();
    const [, grid] = drawn;
    expect([grid?.scale.max, grid?.series[0]?.values]).toEqual([0.5, [0, 3.2, 0]]);
    expect(document.querySelector('#curves')?.closest('section')?.textContent).toContain('3.20');
  });

  it('have keys that hide a line, which stays so with new values', async () => {
    await openConnected();
    const key = (name: string) => screen.getByRole('button', { name: `${name}を表示` });
    const slider = screen.getByRole('slider', { name: '時刻ごとの値' });
    const said = slider.getAttribute('aria-valuetext');
    drawn.length = 0;
    fireEvent.click(key('消費'));
    fireEvent.click(key('上が買電'));
    expect(drawn.map(({ series, scale }) => [series.length, scale.min ?? 0, scale.max])).toEqual([
      [1, 0, 1.5],
      [1, -1.5, 0],
    ]);
    expect(key('発電').getAttribute('aria-disabled')).toBe('true');
    expect(slider.getAttribute('aria-valuetext')).toBe(said);
    server.power = { ...server.power, pv_power_w: [0, 1500, null, 900] };
    await passConnected(75_000);
    expect(key('消費').getAttribute('aria-pressed')).toBe('false');
    expect(drawn.at(-1)?.series).toHaveLength(1);
    // The state of charge has nothing beside it.
    expect(screen.queryByRole('button', { name: /残量/ })).toBeNull();
  });

  it('tell how high the power was within a minute', async () => {
    server.power = {
      ...server.power,
      pv_power_max_w: [0, 1590, null, 0],
      house_power_max_w: [600, 1900, null, 2150],
    };
    await openConnected();
    // The lines show the averages.
    expect(drawn[0]?.series[1]?.values).toEqual([0.5, 0.4, null, 2.1]);
    expect(section('今日の推移')).toContain('消費は最大2.15 kW（0:03）。');
    const slider = screen.getByRole('slider', { name: '時刻ごとの値' });
    fireEvent.keyDown(slider, { key: 'Home' });
    expect(slider.getAttribute('aria-valuetext')).toBe(
      '0:00、発電 0.00 kW、消費 0.50 kW、買電 0.50 kW、蓄電池 0.00 kW、残量 40%（5.2 kWh）',
    );
    expect(document.querySelectorAll('table td:not([class*=_room_])')).toHaveLength(15);
    // Less than four hours are visible then, and the keys go from minute to minute.
    for (let i = 0; i < 3; i++) fireEvent.keyDown(slider, { key: '+' });
    fireEvent.keyDown(slider, { key: 'ArrowRight' });
    expect(slider.getAttribute('aria-valuetext')).toBe(
      '0:01、発電 1.50 kW、消費 0.40 kW（最大1.90 kW）、売電 1.10 kW、蓄電池 0.00 kW、残量 41%（5.3 kWh）',
    );
    const cells = [...document.querySelectorAll('table td:not([class*=_room_])')].map(
      (cell) => cell.textContent,
    );
    expect(cells).toEqual([
      ...['発電', '', '1.50 kW'],
      ...['消費', '最大1.90', '0.40 kW'],
      ...['売電', '', '1.10 kW'],
      ...['蓄電池', '', '0.00 kW'],
      ...['残量', '5.3 kWh', '41%'],
    ]);
  });

  it('have dots on the lines at the selected time', async () => {
    server.power = {
      pv_power_w: [2000, ...new Array(719).fill(0), 1500],
      house_power_w: [...new Array(720).fill(0), null],
      soc_percent: [...new Array(720).fill(0), 25],
    };
    await openConnected();
    fireEvent.keyDown(screen.getByRole('slider'), { key: 'End' });
    const dots = [...document.querySelectorAll<HTMLElement>('[style*="background"]')].map(
      ({ style }) => [style.background, style.left, style.top],
    );
    // Noon, in the middle between margins of 2.125 and 1 rem. Above the plots are 0.5 rem, and below them as much, or
    // 1.5 rem with the hours.
    const noon = 'calc(50% + 0.5625rem)';
    expect(dots).toEqual([
      // Of at most 2 kW.
      ['var(--solar)', noon, 'calc(25% + 0.25rem)'],
      ['var(--battery)', noon, 'calc(75% - 1rem)'],
    ]);
  });

  it('have a line at the present time, which goes on without new values', async () => {
    await openConnected();
    const line = () => screen.getByText('今').style.left;
    expect(line()).toBe('calc(50% + 0.5625rem)');
    sendCollector({ connection: 'offline' });
    await passConnected(61_000);
    // A minute is a 1440th of the width between the margins.
    expect(Number(/([\d.]+)%/.exec(line())?.[1])).toBeCloseTo((721 / 1440) * 100, 3);
  });

  it('are fetched at once and then 15 seconds after each minute', async () => {
    await open();
    // First, it has to be clear that there is a collector.
    expect(requests()).toBe(0);
    send('state', STATE);
    await pass(0);
    expect(server.dates).toEqual({ power: ['2026-12-24'], energy: ['2026-12-24'] });
    await passConnected(14_000);
    expect(requests()).toBe(1);
    await passConnected(2000);
    expect(requests()).toBe(2);
    await passConnected(58_000);
    expect(requests()).toBe(2);
    await passConnected(2000);
    expect(requests()).toBe(3);
    expect(server.dates.energy).toHaveLength(3);
  });

  it('are not fetched while nobody is looking, but at once on return', async () => {
    await openConnected();
    act(() => setVisibility('hidden'));
    await pass(600_000);
    expect(requests()).toBe(1);
    act(() => setVisibility('visible'));
    await pass(0);
    expect(requests()).toBe(2);
  });

  it('leave nothing running while nobody is looking', async () => {
    await openConnected();
    send('state', STATE);
    sendReading();
    expect(vi.getTimerCount()).toBeGreaterThan(0);
    act(() => setVisibility('hidden'));
    // Each query looks once whether it is still needed, up to 30 minutes after it was made.
    await pass(1_810_000);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('do not take the rest with them if a chart fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    chart.isBroken = true;
    await openConnected();
    sendReading();
    expect(section('今日の推移')).toContain('グラフを表示できません');
    expect(totals()).toContain('発電12.3 kWh');
    expect(flow()).toContain('太陽光 3.21 kW');
  });

  it('are not fetched without the server, but as soon as it is back', async () => {
    await openConnected();
    server.overrides.set('GET /api/v1/sites/1/current', () => failure(503, 'unavailable'));
    act(() => FakeEventSource.last.refuse());
    await pass(12_000);
    const before = requests();
    await pass(180_000);
    expect(requests()).toBe(before);
    // Between two attempts, there is nobody to send anything.
    while (FakeEventSource.open.length === 0) await pass(1000);
    send('ping');
    await pass(0);
    expect(requests()).toBe(before + 1);
  });

  it('do not draw the charts again with each reading', async () => {
    await openConnected();
    expect(drawn).toHaveLength(3);
    for (let i = 0; i < 5; i++) {
      sendReading({ pv_power_w: i * 1000 });
      await pass(2000);
    }
    // Nor with an answer that has nothing new for them.
    server.energy = { ...server.energy, pv_wh: 12_500 };
    await pass(10_000);
    expect(totals()).toContain('発電12.5 kWh');
    expect(requests()).toBe(2);
    expect(drawn).toHaveLength(3);
    // Nor when only the line at the present time moves.
    const line = () => screen.getByText('今').style.left;
    const before = line();
    await passConnected(60_000);
    expect(line()).not.toBe(before);
    expect(drawn).toHaveLength(3);
  });

  it('can be zoomed, which stays until the day is over', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:57:40Z'));
    await openConnected();
    const views = () => drawn.slice(-3).map(({ view }) => [view.from, view.to]);
    const bar = () => screen.getByText('元に戻す').previousElementSibling?.textContent;
    zoomTo(0.25, 0.5);
    expect([views(), bar()]).toEqual([new Array(3).fill([360, 720]), '6:00～12:00']);
    server.power = { ...server.power, pv_power_w: [0, 1500, null, -3, 700] };
    await passConnected(70_000);
    expect(drawn.at(-3)?.series[0]?.values).toHaveLength(5);
    sendReading();
    expect(views()).toEqual(new Array(3).fill([360, 720]));
    expect(totals()).toContain('今日の合計');
    await passConnected(80_000);
    expect(server.dates.power.at(-1)).toBe('2026-12-25');
    expect(views()).toEqual(new Array(3).fill([0, 1440]));
  });

  it('are those of the new day after midnight', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:59:40Z'));
    await openConnected();
    expect(server.dates.power).toEqual(['2026-12-24']);
    server.energy = { pv_wh: 0 };
    server.power = {};
    await passConnected(22_000);
    expect(server.dates.power).toEqual(['2026-12-24', '2026-12-25']);
    expect(totals()).toContain('発電0.0 kWh');
    expect(section('今日の推移')).toContain('今日の測定値はまだありません。');
  });

  it('are not called those of today any more if the new day does not come', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:59:40Z'));
    await openConnected();
    expect(totals()).toContain('発電12.3 kWh');
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await passConnected(30_000);
    expect(totals()).toContain('発電－');
    expect(totals()).toContain('今日の合計を取得できません');
  });

  it('end at midnight, also without the server', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:58:30Z'));
    await openConnected();
    sendReading();
    server.overrides.set('GET /api/v1/sites/1/current', () => failure(503, 'unavailable'));
    act(() => FakeEventSource.last.refuse());
    await pass(60_000);
    const before = requests();
    expect(notices()[0]).toContain('サーバーに接続できません');
    expect(totals()).toContain('発電12.3 kWh');
    expect(screen.queryByRole('slider')).not.toBeNull();
    await pass(32_000);
    expect(totals()).toContain('発電－');
    expect(screen.queryByRole('slider')).toBeNull();
    expect(requests()).toBe(before);
  });

  it('do not call an earlier failure one of the new day', async () => {
    vi.setSystemTime(Date.parse('2026-12-24T14:57:40Z'));
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    await openConnected();
    expect(totals()).toContain('取得できません');
    server.overrides.clear();
    await passConnected(60_000);
    expect(totals()).toContain('発電12.3 kWh');
    const answer = later();
    await passConnected(75_000);
    server.overrides.set('GET /api/v1/sites/1/energy', answer.wait);
    await passConnected(10_000);
    expect(server.dates.energy.at(-1)).toBe('2026-12-25');
    expect(totals()).toContain('発電－');
    expect(totals()).not.toContain('取得できません');
  });

  it.each([
    ['fast', 3_600_000 * 20],
    ['slow', -3_600_000 * 20],
  ])('are those of the right day if the clock of the browser is %s', async (_, wrong) => {
    server.now = () => Date.now() - wrong;
    vi.setSystemTime(NOON + wrong);
    await openConnected();
    expect(server.dates.power).toEqual(['2026-12-24']);
    expect(totals()).toContain('発電12.3 kWh');
  });

  it.each([
    // In UTC, it is still the day before.
    ['east', 9, '2026-12-23T18:00:00Z', ['2026-12-23', '2026-12-24']],
    // In UTC, it is already the day after.
    ['west', -8, '2026-12-25T03:00:00Z', ['2026-12-25', '2026-12-24']],
  ])(
    'are found even if the browser does not know the time zone, in the %s',
    async (_, offset, now, dates) => {
      vi.setSystemTime(Date.parse(now));
      server.offset = offset;
      server.users.alice = {
        password: 'secret',
        sites: [{ ...HOME, timezone: 'Mars/Olympus' }],
      };
      await openConnected();
      expect(server.dates.power).toEqual(dates);
      // The same is asked once more, to know the date for everything else.
      expect([...new Set(server.dates.energy)]).toEqual(dates);
      expect(totals()).toContain('発電12.3 kWh');
      expect(section('今日の推移')).toContain('発電は最大');
    },
  );

  it('say from when they are if they cannot be renewed for 3 minutes', async () => {
    await openConnected();
    server.overrides.set('GET /api/v1/sites/1/energy', () => failure(500, 'internal'));
    const region = screen.getByRole('region', { name: '今日の合計' });
    await passConnected(170_000);
    expect(requests()).toBeGreaterThan(2);
    expect(totals()).not.toContain('時点');
    expect(region.hasAttribute('data-stale')).toBe(false);
    await passConnected(30_000);
    expect(totals()).toContain('発電12.3 kWh');
    expect(totals()).toContain('12:00時点');
    expect(totals()).not.toContain('取得できません');
    expect(region.hasAttribute('data-stale')).toBe(true);
    // The curves are still renewed.
    expect(section('今日の推移')).not.toContain('時点');

    server.overrides.clear();
    server.overrides.set('GET /api/v1/sites/1/power', () => failure(500, 'internal'));
    await passConnected(240_000);
    expect(totals()).not.toContain('時点');
    expect(region.hasAttribute('data-stale')).toBe(false);
    expect(section('今日の推移')).toMatch(/12:0\d時点/);
    expect(section('今日の推移')).toContain('発電は最大');
  });

  it('do not need each other', async () => {
    const energy = 'GET /api/v1/sites/1/energy';
    server.overrides.set(energy, () => failure(500, 'internal'));
    await openConnected();
    expect(totals()).toContain('今日の合計を取得できません');
    expect(section('今日の推移')).toContain('発電は最大');
    // It says so until it has worked, also during the next attempt.
    const answer = later();
    server.overrides.set(energy, (request) =>
      new URL(request.url).searchParams.get('unit') === 'day'
        ? answer.wait()
        : failure(500, 'internal'),
    );
    await passConnected(16_000);
    expect(server.dates.energy).toHaveLength(2);
    expect(totals()).toContain('今日の合計を取得できません');
    server.overrides.clear();
    answer.answer(json({ items: [energyOf('2026-12-24', server.energy)] }));
    await pass(0);
    expect(totals()).toContain('発電12.3 kWh');
    expect(totals()).not.toContain('今日の合計を取得できません');
  });

  it('are curves alone that cannot be fetched, too', async () => {
    server.overrides.set('GET /api/v1/sites/1/power', () => failure(500, 'internal'));
    await openConnected();
    expect(totals()).toContain('発電12.3 kWh');
    expect(section('今日の推移')).toContain('今日の推移を取得できません');
  });

  it('explain what is special about them', async () => {
    server.energy = { ...server.energy, gap_from: '2026-12-23T14:10:00Z' };
    await openConnected();
    expect(totals()).toContain('今日の合計＊');
    expect(totals()).toContain('＊測定が途切れていたため、昨日 23:10から');
  });

  it('say so if energy was lost because the device was replaced', async () => {
    server.energy = { ...server.energy, device_replaced: true };
    await openConnected();
    expect(totals()).toContain('＊機器を交換したため、');
  });

  it('have a share that is not all of it if a little was bought', async () => {
    const part = () => document.querySelector('[class*=_today_] [class*=_part_]');
    server.energy = { pv_wh: 12_340, house_wh: 20_000, bought_wh: 80, sold_wh: 80 };
    await openConnected();
    expect(section('自給率')).toContain('今日 99%以上');
    // The ring is not closed.
    const [length = 100] = part()?.getAttribute('stroke-dasharray')?.split(' ').map(Number) ?? [];
    expect(length).toBeLessThan(96);
    cleanup();
    server.energy = { pv_wh: 12_340, house_wh: 3_000, bought_wh: 40, sold_wh: 80 };
    await openConnected();
    expect(section('自給率')).toContain('今日 100%');
    expect(part()?.getAttribute('stroke-dasharray')).toBe('100 100');
  });

  it('need no explanation if there are none', async () => {
    server.energy = { gap_from: '2026-12-23T14:10:00Z', resets: 1 };
    await openConnected();
    expect(totals()).toContain('発電－');
    expect(totals()).not.toContain('＊');
  });

  it('do not show less than nothing', async () => {
    server.energy = { pv_wh: 0, house_wh: -3, bought_wh: 0, sold_wh: 0 };
    await openConnected();
    expect(section('自給率')).toContain('今日 －');
    expect(totals()).toContain('消費0.0 kWh');
  });

  it('are dimmed with the values above', async () => {
    await openConnected();
    sendReading();
    sendCollector({ connection: 'offline' });
    expect(screen.getByRole('region', { name: '今日の合計' }).hasAttribute('data-stale')).toBe(
      true,
    );
  });
});

it('ends with the logout', async () => {
  await open();
  const before = server.requests.length;
  await act(async () => void store.logout());
  await pass(300_000);
  expect(server.requests.slice(before)).toEqual(['POST /api/v1/auth/logout']);
  expect(FakeEventSource.open).toHaveLength(0);
});
