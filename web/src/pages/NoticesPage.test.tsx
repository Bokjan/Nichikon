import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { StrictMode } from 'react';
import { MemoryRouter, useNavigate } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { Events, LiveState, Reading } from '../api/client';
import { LOST_MS, SETTLE_MS } from '../live/connection';
import { SessionStore } from '../session/store';
import { FakeEventSource, reading, STATE } from '../test/eventSource';
import { setVisibility } from '../test/page';
import { FakeServer, failure, HOME, json, later } from '../test/server';

type Event = Events['events'][number];

const EVENTS = 'GET /api/v1/sites/1/events';
const SEEN = 'PUT /api/v1/sites/1/events/seen';
const MINUTE = 60_000;
/** Noon in Japan. */
const NOON = Date.parse('2026-12-24T03:00:00Z');

const event = (change: Partial<Event> = {}): Event => ({
  kind: 'fault',
  start: '2026-12-22T06:12:00Z',
  end: '2026-12-22T06:59:00Z',
  ending: 'ended',
  code: 101,
  step_s: 60,
  is_new: false,
  ...change,
});
const OFFLINE = event({
  ...{ kind: 'collector_offline', code: null },
  ...{ start: '2026-12-21T02:14:00Z', end: '2026-12-21T05:13:00Z' },
});
/** Months ago, of which only the hours are known. */
const OLD = event({
  ...{ start: '2025-08-12T12:00:00Z', end: '2025-08-12T14:00:00Z' },
  ...{ code: 205, step_s: 3600 },
});

let server: FakeServer;

beforeEach(() => {
  vi.useFakeTimers({ now: NOON, shouldAdvanceTime: false });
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

/** The same while the server goes on saying something. */
async function passConnected(ms: number) {
  for (let left = ms; left > 0; left -= 9000) {
    sendReading();
    await pass(Math.min(left, 9000));
  }
}

let go: ReturnType<typeof useNavigate>;

function Navigate() {
  go = useNavigate();
  return null;
}

async function move(to: string) {
  act(() => void go(to));
  await pass(0);
}

async function open() {
  render(
    <StrictMode>
      <MemoryRouter initialEntries={['/sites/1/notices']}>
        <App store={new SessionStore()} />
        <Navigate />
      </MemoryRouter>
    </StrictMode>,
  );
  await pass(0);
  screen.getByRole('heading', { level: 1 });
}

const send = (event: 'state' | 'reading', data: unknown) =>
  act(() => FakeEventSource.last.send(event, data));
const sendReading = (change: Partial<Reading> = {}) =>
  send('reading', reading({ ts: new Date(Date.now() - 1000).toISOString(), ...change }));
const sendState = (change: Partial<LiveState> = {}) => send('state', { ...STATE, ...change });
const sendCollector = (change: Partial<LiveState['collector']>) =>
  sendState({ collector: { ...STATE.collector, ...change } });

async function openConnected() {
  await open();
  sendState();
  sendReading();
  await pass(0);
}

const section = (name: string) => screen.getByRole('region', { name });
const now = () => section('今').textContent ?? '';
const past = () => section('これまで').textContent ?? '';
const rows = () =>
  within(section('これまで'))
    .queryAllByRole('listitem')
    .map((row) => row.textContent?.trim());
const OLDER = /^これより前のお知らせを表示/;
const olderButton = () => screen.getByRole('button', { name: OLDER });
const hasOlderButton = () => screen.queryByRole('button', { name: OLDER }) !== null;
const pressOlder = () =>
  act(() => {
    olderButton().focus();
    fireEvent.click(olderButton());
  });

describe('now', () => {
  it('says that there is nothing only once the server has said so', async () => {
    await open();
    expect(now()).toBe('今接続しています…');
    sendState();
    expect(now()).toBe('今確認しています…');
    sendReading();
    expect(now()).toBe('今異常はありません。');
  });

  it.each([
    [{ fault: null }, {}, '機器の異常の有無は分かりません。'],
    [{}, { grid: null }, '自立運転中かどうかは分かりません。'],
    [{ fault: null }, { grid: null }, '機器の異常の有無と、自立運転中かどうかは分かりません。'],
  ] as const)('does not claim more than is known (%#)', async (value, state, text) => {
    await open();
    sendState(state);
    sendReading(value);
    expect(now()).toBe(`今お知らせはありません。${text}`);
  });

  it('has all the notices of the present, with their links', async () => {
    await openConnected();
    sendReading({ fault: true });
    sendState({ grid: 'islanded' });
    expect(now()).toContain('機器に異常があります');
    expect(now()).toContain('自立運転中です');
    expect(now()).not.toContain('ありません。');
    sendCollector({ connection: 'offline' });
    expect(now()).toContain('コレクターと通信できません');
    // What was the case is not said to be so now.
    expect(now()).toContain('機器に異常がありました');
    const link = within(section('今')).getByRole('link');
    expect(link.getAttribute('href')).toBe('/sites/1/settings/collector');
  });

  it('says when values are old, without a reason that is known', async () => {
    await openConnected();
    for (let i = 0; i < 25; i++) {
      act(() => FakeEventSource.last.send('ping'));
      await pass(9000);
    }
    expect(now()).toContain('新しい測定値が届いていません');
    expect(now()).toContain('最後の測定：11:59');
    expect(now()).not.toContain('異常はありません');
  });

  it('never says that there is nothing without the server', async () => {
    await open();
    act(() => FakeEventSource.last.break());
    await pass(LOST_MS + 1000);
    expect(now()).toContain('サーバーに接続できません');
    expect(now()).not.toContain('異常はありません');
  });

  it('waits for a collector that is expected back', async () => {
    await openConnected();
    sendCollector({ connection: 'connecting' });
    expect(now()).toBe('今コレクターの接続を待っています。');
  });

  it('says that nothing has been set up, and where the values will be', async () => {
    await open();
    sendCollector({ connection: 'offline', device: 'unknown', last_seen_at: null });
    await pass(SETTLE_MS);
    expect(now()).toContain('まだ測定を始めていません');
    expect(now()).toContain('「現在」に発電や蓄電池の様子が表示されます');
    expect(now()).not.toContain('異常はありません');
  });
});

describe('the past', () => {
  it('has what is over by day, each with a link to that day', async () => {
    const unknown = event({
      ...{ kind: 'device_not_found', ending: 'unknown', code: null },
      ...{ start: '2026-12-22T01:00:00Z', end: '2026-12-22T01:30:00Z' },
    });
    const ongoing = event({
      ...{ kind: 'islanded', ending: 'ongoing', end: null },
      start: '2026-12-24T02:00:00Z',
    });
    server.happened.events = [ongoing, event(), unknown, OFFLINE];
    await openConnected();
    sendState({ grid: 'islanded' });
    const days = screen.getAllByRole('heading', { level: 3 }).map((day) => day.textContent);
    expect(days).toEqual(['12月22日（火）', '12月21日（月）']);
    expect(rows()).toEqual([
      '機器に異常がありました（コード101） 15:12～15:59（47分）',
      '蓄電システムが応答しませんでした 10:00から10:30までは続いていました。その後は分かりません。',
      'コレクターと通信できませんでした 11:14～14:13（2時間59分）',
    ]);
    const links = within(section('これまで')).getAllByRole('link');
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/sites/1/history/day/2026-12-22',
      '/sites/1/history/day/2026-12-22',
      '/sites/1/history/day/2026-12-21',
    ]);
    expect(hasOlderButton()).toBe(false);
    expect(screen.getByText(/12月1日（火）から記録しています。/)).toBeDefined();
  });

  it.each([
    [{ fault: true }, {}, 'fault', '機器に異常が'],
    [{}, { grid: 'islanded' }, 'islanded', '自立運転'],
    [
      {},
      { collector: { ...STATE.collector, device: 'not_found' } },
      'device_not_found',
      '応答しま',
    ],
    [
      ...[{}, { collector: { ...STATE.collector, connection: 'offline' } }],
      ...['collector_offline', 'コレクターと通信できま'],
    ],
  ] as [Partial<Reading>, Partial<LiveState>, Event['kind'], string][])(
    'always has an event in one of the parts, whichever is told first (%#)',
    async (value, state, kind, title) => {
      const start = '2026-12-24T02:00:00Z';
      server.happened.events = [event({ kind, start, code: null, end: null, ending: 'ongoing' })];
      await openConnected();
      sendState(state);
      sendReading(value);
      expect(now()).toContain(title);
      expect(rows()).toEqual([]);
      // Over for the stream, but not yet for the list.
      sendState();
      sendReading();
      expect(now()).toBe('今異常はありません。');
      expect(rows()).toHaveLength(1);
      expect(rows()[0]).toContain(title);
      expect(rows()[0]).toContain('11:00～（終わった時刻を確認しています）');
      server.happened.events = [event({ kind, start, code: null, end: '2026-12-24T03:00:00Z' })];
      await passConnected(13_000);
      expect(rows()[0]).toContain('11:00～12:00（1時間）');
    },
  );

  it('does not say that something is over without knowing it', async () => {
    const ongoing = { code: null, end: null, ending: 'ongoing' } as const;
    server.happened.events = [event(ongoing), event({ ...ongoing, kind: 'islanded' })];
    await open();
    expect(rows()).toEqual([]);
    sendCollector({ connection: 'connecting' });
    sendReading();
    expect(rows()).toEqual([]);
    sendState({ grid: null });
    sendReading({ fault: null });
    expect(rows()).toEqual([]);
  });

  it('says that it has found nothing, and not that there was nothing', async () => {
    await openConnected();
    expect(rows()).toEqual([]);
    expect(past()).toContain('これまでのお知らせは見つかりませんでした。');
    expect(screen.getByText(/それより前にあったかどうかは分かりません。/)).toBeDefined();
  });

  it('says if there are more than it has', async () => {
    server.happened = { ...server.happened, events: [event()], truncated: ['fault'] };
    await openConnected();
    expect(past()).toContain('件数が多いため、新しいものだけを表示しています。');
  });

  it('says of what is older that there is more only once that is shown', async () => {
    server.happened = { ...server.happened, events: [event()], older_before: '2026-11-24' };
    server.older = [OLD];
    server.overrides.set(EVENTS, (request) =>
      request.url.includes('before=')
        ? json({ ...server.happened, events: [OLD], truncated: ['fault'], seen: null })
        : json(server.happened),
    );
    await openConnected();
    expect(past()).not.toContain('件数が多いため');
    pressOlder();
    await pass(0);
    expect(past()).toContain('件数が多いため、新しいものだけを表示しています。');
  });

  it('leaves out what only a newer server knows', async () => {
    server.happened.events = [event({ kind: 'later' as Event['kind'] }), OFFLINE];
    await openConnected();
    expect(rows()).toHaveLength(1);
  });

  it('shows what is older on request, as exactly as it is known', async () => {
    server.happened = { ...server.happened, events: [event()], older_before: '2026-11-24' };
    server.older = [OLD];
    await openConnected();
    expect(rows()).toHaveLength(1);
    expect(past()).not.toContain('の間');
    expect(hasOlderButton()).toBe(true);
    pressOlder();
    await pass(0);
    expect(rows()[1]).toBe('機器に異常がありました（コード205） 21:00～23:00の間');
    expect(screen.getByRole('heading', { name: '2025年8月12日（火）' })).toBeDefined();
    expect(past()).toContain('1時間ごとの記録しか残っていない');
    expect(hasOlderButton()).toBe(false);
    // The button is gone. What came instead has the focus.
    expect(document.activeElement?.getAttribute('href')).toBe('/sites/1/history/day/2025-08-12');
  });

  it('keeps the order if something recent has begun before all that is older', async () => {
    const long = event({ start: '2025-07-01T03:00:00Z', end: '2026-12-01T03:00:00Z' });
    server.happened = { ...server.happened, events: [event(), long], older_before: '2026-11-24' };
    server.older = [OLD];
    await openConnected();
    pressOlder();
    await pass(0);
    const days = screen.getAllByRole('heading', { level: 3 }).map((day) => day.textContent);
    expect(days).toEqual(['12月22日（火）', '2025年8月12日（火）', '2025年7月1日（火）']);
    expect(document.activeElement?.textContent).toContain('コード205');
  });

  it('says that there is nothing older', async () => {
    server.happened = { ...server.happened, older_before: '2026-11-24' };
    await openConnected();
    expect(past()).toContain('これまでのお知らせは、11月24日（火）以降には見つかりませんでした。');
    expect(past()).toContain('これより前のお知らせは見つかりませんでした。');
    expect(hasOlderButton()).toBe(false);
  });

  it('gives the focus to what comes later than the button goes', async () => {
    server.happened = { ...server.happened, events: [event()], older_before: '2026-11-24' };
    const { answer, wait } = later();
    let count = 0;
    server.overrides.set(EVENTS, (request) => {
      if (!request.url.includes('before=')) return Response.json(server.happened);
      count += 1;
      return wait();
    });
    await openConnected();
    expect(count).toBe(1);
    pressOlder();
    await pass(1000);
    expect(past()).toContain('読み込んでいます…');
    answer(Response.json({ ...server.happened, events: [OLD], older_before: null, seen: null }));
    await pass(0);
    expect(rows()).toHaveLength(2);
    expect(document.activeElement?.textContent).toContain('コード205');
  });

  it('does not take the focus from something else when what is older arrives', async () => {
    server.happened = { ...server.happened, events: [event()], older_before: '2026-11-24' };
    const { answer, wait } = later();
    server.overrides.set(EVENTS, (request) =>
      request.url.includes('before=') ? wait() : json(server.happened),
    );
    await openConnected();
    pressOlder();
    const [link] = within(section('これまで')).getAllByRole('link');
    act(() => link?.focus());
    answer(json({ ...server.happened, events: [OLD], older_before: null, seen: null }));
    await pass(0);
    expect(rows()).toHaveLength(2);
    expect(document.activeElement).toBe(link);
  });

  it('tries what is older again, which keeps nothing else waiting', async () => {
    server.happened = { ...server.happened, events: [event()], older_before: '2026-11-24' };
    server.older = [OLD];
    server.overrides.set(EVENTS, (request) =>
      request.url.includes('before=') ? failure(500, 'internal') : json(server.happened),
    );
    await openConnected();
    expect(server.seen).toHaveLength(1);
    pressOlder();
    expect(past()).toContain('これより前のお知らせを取得できません');
    server.overrides.delete(EVENTS);
    await passConnected(MINUTE);
    expect(past()).not.toContain('取得できません');
    expect(rows()).toHaveLength(2);
  });

  it('says that it could not be loaded, and goes on until it is', async () => {
    server.happened.events = [event()];
    server.overrides.set(EVENTS, () => failure(503, 'unavailable'));
    await openConnected();
    expect(past()).toContain('読み込んでいます…');
    await pass(4000);
    expect(past()).toContain('これまでのお知らせを取得できません');
    expect(past()).toContain('つながると自動で表示します。');
    // The other half does not depend on it.
    expect(now()).toBe('今異常はありません。');
    server.overrides.delete(EVENTS);
    await passConnected(10_000);
    expect(past()).not.toContain('取得できません');
    expect(rows()).toHaveLength(1);
  });

  it('keeps what it has, and says from when it is', async () => {
    server.happened.events = [event()];
    await openConnected();
    server.overrides.set(EVENTS, () => failure(503, 'unavailable'));
    await passConnected(2 * MINUTE);
    expect(past()).not.toContain('時点');
    await passConnected(2 * MINUTE);
    expect(rows()).toHaveLength(1);
    expect(past()).toMatch(/12:0\d時点/);
  });

  it('asks again each minute, and soon after something has changed', async () => {
    await openConnected();
    const asked = () => server.count(EVENTS);
    const first = asked();
    await passConnected(MINUTE);
    expect(asked()).toBe(first + 1);
    sendCollector({ connection: 'offline' });
    await pass(1000);
    server.happened.events = [OFFLINE];
    await pass(12_000);
    expect(asked()).toBe(first + 2);
    expect(rows()).toHaveLength(1);
  });

  it('asks for nothing while nobody is looking', async () => {
    await openConnected();
    const asked = server.requests.length;
    act(() => setVisibility('hidden'));
    await pass(10 * MINUTE);
    expect(server.requests.length).toBe(asked);
    expect(FakeEventSource.open).toEqual([]);
    act(() => setVisibility('visible'));
    await pass(0);
    expect(server.requests.slice(asked)).toContain(EVENTS);
    expect(FakeEventSource.open).toHaveLength(1);
  });
});

describe('what is new', () => {
  const MARKS = [1, 2, 3].map((day) => ({
    events_at: `2026-12-2${day}T00:00:00Z`,
    readings_at: `2026-12-2${day}T01:00:00Z`,
  }));
  const [FIRST, SECOND, THIRD] = MARKS as [Events['seen'], Events['seen'], Events['seen']];
  /** The server knows then what the user has seen. */
  const answerNext = (change: Partial<Events>) => {
    server.happened = { ...server.happened, ...change };
  };

  it('is marked with a word, also after the server knows that it has been seen', async () => {
    answerNext({ events: [event({ is_new: true }), OFFLINE], seen: FIRST });
    await openConnected();
    const marked = () => rows().map((row) => row?.includes('新着'));
    expect(marked()).toEqual([true, false]);
    expect(server.seen).toEqual([FIRST]);
    answerNext({ events: [event(), OFFLINE], seen: SECOND });
    await passConnected(3 * MINUTE);
    expect(marked()).toEqual([true, false]);
    // The marks go on with each reading. That is nothing new.
    expect(server.seen).toEqual([FIRST]);

    const later = event({ start: '2026-12-24T02:00:00Z', end: '2026-12-24T02:30:00Z' });
    answerNext({ events: [{ ...later, is_new: true }, event(), OFFLINE], seen: THIRD });
    await passConnected(MINUTE);
    expect(marked()).toEqual([true, true, false]);
    expect(server.seen).toEqual([FIRST, THIRD]);
    // Nothing has changed since, as when an answer comes from before.
    await passConnected(2 * MINUTE);
    expect(server.seen).toEqual([FIRST, THIRD]);
  });

  it('keeps the mark of what went on when it was seen', async () => {
    const start = '2026-12-24T02:00:00Z';
    answerNext({ events: [event({ start, end: null, ending: 'ongoing', is_new: true })] });
    await openConnected();
    sendReading({ fault: true });
    expect(rows()).toEqual([]);
    answerNext({ events: [event({ start, end: '2026-12-24T03:01:00Z' })] });
    await passConnected(MINUTE);
    expect(rows()[0]).toContain('新着');
  });

  it('is known of what is older before the server is told', async () => {
    answerNext({ events: [], older_before: '2026-11-24', seen: FIRST });
    server.older = [{ ...OLD, is_new: true }];
    const { answer, wait } = later();
    server.overrides.set(EVENTS, (request) =>
      request.url.includes('before=') ? wait() : Response.json(server.happened),
    );
    await openConnected();
    expect(server.seen).toEqual([]);
    answer(Response.json({ ...server.happened, events: server.older, seen: null }));
    await pass(0);
    expect(server.seen).toEqual([FIRST]);
    expect(olderButton().textContent).toContain('新着');
    pressOlder();
    await pass(0);
    expect(rows()[0]).toContain('新着');
  });

  it('is not told to have been seen in a hidden tab', async () => {
    answerNext({ events: [event({ is_new: true })], seen: FIRST });
    const { answer, wait } = later();
    server.overrides.set(EVENTS, wait);
    await openConnected();
    act(() => setVisibility('hidden'));
    answer(Response.json(server.happened));
    await pass(MINUTE);
    expect(server.seen).toEqual([]);
    server.overrides.delete(EVENTS);
    act(() => setVisibility('visible'));
    await pass(0);
    expect(server.seen).toEqual([FIRST]);
  });

  it('is told again with the next answer if that has failed, and nobody notices', async () => {
    answerNext({ events: [event({ is_new: true })], seen: FIRST });
    server.overrides.set(SEEN, () => failure(503, 'unavailable'));
    await openConnected();
    expect(server.count(SEEN)).toBe(1);
    expect(screen.queryByText(/取得できません|問題|混み合って/)).toBeNull();
    server.overrides.delete(SEEN);
    await passConnected(MINUTE);
    expect(server.count(SEEN)).toBe(2);
    expect(server.seen).toEqual([FIRST]);
  });
});

describe('what is new and goes on', () => {
  const start = '2026-12-24T02:00:00Z';
  const goesOn = (kind: Event['kind'], change: Partial<Event> = {}) =>
    event({ kind, start, code: null, end: null, ending: 'ongoing', is_new: true, ...change });
  const bell = () => screen.getAllByRole('link', { name: /^お知らせ/ })[0];
  const hasDot = () => bell()?.querySelector('circle') !== null;

  it('is not seen before the stream has said so, and then at once', async () => {
    server.happened.events = [goesOn('fault'), OFFLINE];
    server.hasNew = true;
    await open();
    await pass(5000);
    expect(server.seen).toEqual([]);
    sendState();
    sendReading({ fault: true });
    await pass(0);
    expect(now()).toContain('機器に異常があります');
    expect(server.seen).toEqual([server.happened.seen]);
  });

  it('is seen as a row if the stream says that it is over', async () => {
    server.happened.events = [goesOn('fault')];
    await openConnected();
    expect(rows()).toHaveLength(1);
    expect(server.seen).toHaveLength(1);
  });

  it('is not seen while the collector is expected back', async () => {
    server.happened.events = [goesOn('collector_offline')];
    await open();
    sendCollector({ connection: 'connecting' });
    await pass(1000);
    expect(server.seen).toEqual([]);
    sendCollector({ connection: 'offline' });
    await pass(0);
    expect(server.seen).toHaveLength(1);
  });

  it('is not seen while another notice hides it, until the list says how it is', async () => {
    server.happened.events = [goesOn('device_not_found')];
    server.hasNew = true;
    await openConnected();
    // The first answer came before the stream, which says something else than the list.
    server.seen.length = 0;
    await move('/account');
    server.hasNew = true;
    await pass(MINUTE);
    expect(hasDot()).toBe(true);
    await move('/sites/1/notices');
    sendCollector({ connection: 'offline', device: 'not_found' });
    const asked = server.requests.length;
    for (let i = 0; i < 4; i++) {
      act(() => FakeEventSource.last.send('ping'));
      await pass(MINUTE / 4);
    }
    expect(now()).toContain('コレクターと通信できません');
    expect(rows()).toEqual([]);
    expect(server.count(SEEN)).toBe(1);
    expect(hasDot()).toBe(true);
    // Only the list, once after the change and once each minute.
    expect(server.requests.slice(asked).filter((name) => name === EVENTS).length).toBeLessThan(4);
    // Now nobody can say whether it goes on, which is a row.
    server.happened.events = [
      goesOn('collector_offline'),
      goesOn('device_not_found', { ending: 'unknown', end: '2026-12-24T03:01:00Z' }),
    ];
    for (let i = 0; i < 5; i++) {
      act(() => FakeEventSource.last.send('ping'));
      await pass(MINUTE / 4);
    }
    expect(rows()).toHaveLength(1);
    expect(server.count(SEEN)).toBe(2);
    expect(hasDot()).toBe(false);
  });

  it('keeps the dot for as long as nobody has seen it', async () => {
    server.happened.events = [goesOn('fault')];
    server.hasNew = true;
    await open();
    await move('/account');
    expect(hasDot()).toBe(true);
    await move('/sites/1/notices');
    act(() => FakeEventSource.last.break());
    await pass(5 * MINUTE);
    expect(now()).toContain('サーバーに接続できません');
    expect(server.count(SEEN)).toBe(0);
    expect(hasDot()).toBe(true);
  });

  it('is seen without the stream if the server says it in another way', async () => {
    server.happened.events = [goesOn('fault')];
    const current = { site: HOME, ...STATE, reading: reading({ fault: true }) };
    server.overrides.set('GET /api/v1/sites/1/current', () => json(current));
    await open();
    expect(server.seen).toEqual([]);
    act(() => FakeEventSource.last.refuse());
    await pass(0);
    expect(now()).toContain('機器に異常があります');
    expect(server.seen).toHaveLength(1);
  });

  it('is not seen if this page does not know what it is', async () => {
    server.happened.events = [event({ kind: 'later' as Event['kind'], is_new: true })];
    await openConnected();
    await passConnected(2 * MINUTE);
    expect(server.count(SEEN)).toBe(0);
  });
});

describe('another visit', () => {
  it('does not mark again what was seen on the last one', async () => {
    const isNew = { is_new: true };
    server.happened = {
      ...server.happened,
      ...{ events: [event(isNew)], older_before: '2026-11-24' },
    };
    server.older = [{ ...OLD, ...isNew }];
    await openConnected();
    expect(past().match(/新着/g)).toHaveLength(2);
    expect(server.seen).toHaveLength(1);
    await move('/account');
    await pass(1000);
    const { answer, wait } = later();
    server.overrides.set(EVENTS, wait);
    await move('/sites/1/notices');
    // Both lists are still those of the last visit.
    expect(rows()).toHaveLength(1);
    expect(past()).not.toContain('新着');
    expect(server.seen).toHaveLength(1);
    answer(json({ ...server.happened, events: [event()] }));
    await pass(0);
    expect(past()).not.toContain('新着');
    expect(server.seen).toHaveLength(2);
  });

  it('of another home begins from the start', async () => {
    const isNew = { is_new: true };
    server.happened = {
      ...server.happened,
      ...{ events: [event(isNew)], older_before: '2026-11-24' },
    };
    server.older = [OLD];
    await openConnected();
    pressOlder();
    await pass(0);
    expect(rows()).toHaveLength(2);
    expect(localStorage.getItem('nichikon.site')).toBe('1');
    // The same times, but they were seen there.
    server.happened = { ...server.happened, events: [event()] };
    await move('/sites/2/notices');
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('実家のお知らせ');
    expect(rows()).toHaveLength(1);
    expect(olderButton()).toBeDefined();
    expect(past()).not.toContain('新着');
    expect(server.requests.filter((name) => name.startsWith('PUT'))).toEqual([
      SEEN,
      'PUT /api/v1/sites/2/events/seen',
    ]);
    expect(localStorage.getItem('nichikon.site')).toBe('2');
  });
});

it('tells the server one thing after the other', async () => {
  server.happened.events = [event({ is_new: true })];
  const { answer, wait } = later();
  server.overrides.set(SEEN, wait);
  await openConnected();
  const changed = { events_at: '2026-12-24T03:01:00Z', readings_at: '2026-12-24T03:01:00Z' };
  server.happened = { ...server.happened, seen: changed };
  sendCollector({ connection: 'offline' });
  // Before the first request is given up.
  await pass(12_500);
  expect(server.count(EVENTS)).toBeGreaterThan(1);
  expect(server.count(SEEN)).toBe(1);
  answer(new Response(null, { status: 204 }));
  await pass(0);
  server.overrides.delete(SEEN);
  await passConnected(MINUTE);
  expect(server.seen).toEqual([changed]);
});

it('ends when the home is not shared any more', async () => {
  await openConnected();
  server.overrides.set(EVENTS, () => failure(404, 'not_found'));
  await passConnected(MINUTE);
  expect(screen.getByRole('heading', { level: 1 }).textContent).not.toBe('自宅のお知らせ');
});
