import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { StrictMode } from 'react';
import { MemoryRouter, useLocation, useNavigate } from 'react-router';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import { SessionStore } from '../session/store';
import { FakeEventSource, STATE } from '../test/eventSource';
import { setVisibility } from '../test/page';
import { FakeServer, failure, HOME, json, later, PARENTS } from '../test/server';

const UNREAD = 'GET /api/v1/sites/1/events/unread';
const UNREAD_OF_PARENTS = 'GET /api/v1/sites/2/events/unread';
const SEEN = 'PUT /api/v1/sites/1/events/seen';
const MINUTE = 60_000;
const NEW = 'お知らせ（新着あり）';

let server: FakeServer;
let isWide: boolean;
let go: ReturnType<typeof useNavigate>;
let path: string;

function Address() {
  go = useNavigate();
  path = useLocation().pathname;
  return null;
}

/** Loading it takes real time, for which the tests do not wait. */
beforeAll(() => import('../pages/HistoryPage'));

beforeEach(() => {
  vi.useFakeTimers({ now: Date.parse('2026-12-24T03:00:00Z'), shouldAdvanceTime: false });
  isWide = false;
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: isWide && query === '(min-width: 60em)',
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  server = new FakeServer();
  server.user = 'alice';
  setVisibility('visible');
});

/** Lets time pass. Answers arrive in several steps, each of which takes a moment. */
async function pass(ms: number) {
  await act(() => vi.advanceTimersByTimeAsync(ms));
  for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(1));
}

async function open(at: string) {
  render(
    <StrictMode>
      <MemoryRouter initialEntries={[at]}>
        <App store={new SessionStore()} />
        <Address />
      </MemoryRouter>
    </StrictMode>,
  );
  await pass(0);
  screen.getByRole('heading', { level: 1 });
}

async function move(to: string) {
  act(() => void go(to));
  await pass(0);
}

/** That of a phone, and that in the menu of a wide screen. A style sheet hides one of them. */
const ways = () => screen.queryAllByRole('link', { name: /^お知らせ/ });
/** Both always say the same, and show it. */
function hasDot(): boolean {
  const [bell, entry, ...others] = ways();
  expect(others).toEqual([]);
  const said = [bell?.getAttribute('aria-label'), entry?.querySelector('[class*=words]')];
  const texts = said.map((one) => (one instanceof Element ? one.textContent : one));
  const isNew = texts[0] === NEW;
  expect(texts).toEqual(Array(2).fill(isNew ? NEW : 'お知らせ'));
  expect([bell, entry].map((way) => way?.querySelectorAll('circle').length)).toEqual(
    Array(2).fill(isNew ? 1 : 0),
  );
  return isNew;
}

describe('the ways to the page', () => {
  it('are there for everybody who sees the home, but not in the bar of a phone', async () => {
    await open('/sites/2');
    expect(ways().map((way) => way.getAttribute('href'))).toEqual(
      Array(2).fill('/sites/2/notices'),
    );
    const [, bar] = screen.getAllByRole('navigation', { name: 'メニュー' });
    const names = () =>
      within(bar as HTMLElement)
        .getAllByRole('link')
        .map((link) => link.textContent);
    expect(names()).toEqual(['現在', '履歴']);
    await move('/sites/1');
    expect(names()).toEqual(['現在', '履歴', '設定']);
  });

  it('say where one is', async () => {
    await open('/sites/1/history');
    const current = () => ways().map((way) => way.getAttribute('aria-current'));
    expect(current()).toEqual([null, null]);
    fireEvent.click(ways()[0] as HTMLElement);
    await pass(0);
    expect(path).toBe('/sites/1/notices');
    expect(current()).toEqual(['page', 'page']);
  });

  it('lead to the last home from a screen that belongs to none', async () => {
    localStorage.setItem('nichikon.site', '2');
    await open('/account');
    expect(ways().map((way) => way.getAttribute('href'))).toEqual(
      Array(2).fill('/sites/2/notices'),
    );
    expect(server.count(UNREAD_OF_PARENTS)).toBe(1);
  });

  it.each([
    ['without a home', [], '/account'],
    ['at the address of a home that is not there', [HOME], '/sites/99'],
  ])('are missing %s, and nothing is asked', async (_, sites, at) => {
    server.users.alice = { password: '', sites: [...sites] };
    await open(at);
    expect(ways()).toEqual([]);
    expect(server.requests.filter((request) => request.endsWith('/unread'))).toEqual([]);
  });

  it('are not there before the login, and nothing is asked', async () => {
    server.user = null;
    await open('/sites/1');
    await pass(2 * MINUTE);
    expect(ways()).toEqual([]);
    expect(server.count(UNREAD)).toBe(0);
  });
});

describe('the dot', () => {
  it('is there if there is something new, asked for once a minute for all places', async () => {
    await open('/sites/1/history');
    expect(hasDot()).toBe(false);
    expect(server.count(UNREAD)).toBe(1);
    server.hasNew = true;
    await pass(MINUTE + 20_000);
    expect(hasDot()).toBe(true);
    const count = server.count(UNREAD);
    await pass(5 * MINUTE);
    expect(server.count(UNREAD)).toBe(count + 5);
    // Somebody has seen it on another device.
    server.hasNew = false;
    await pass(MINUTE);
    expect(hasDot()).toBe(false);
  });

  it('is asked for when the tab becomes visible again, and not before', async () => {
    server.hasNew = true;
    await open('/sites/1/history');
    act(() => setVisibility('hidden'));
    await pass(10 * MINUTE);
    expect(server.count(UNREAD)).toBe(1);
    const { wait, answer } = later();
    server.overrides.set(UNREAD, wait);
    act(() => setVisibility('visible'));
    await pass(0);
    expect(server.count(UNREAD)).toBe(2);
    // It does not go and come back while the answer is on its way.
    expect(hasDot()).toBe(true);
    answer(json({ has_new: false }));
    await pass(0);
    expect(hasDot()).toBe(false);
  });

  it('is that of the home that is shown', async () => {
    server.overrides.set(UNREAD_OF_PARENTS, () => json({ has_new: true }));
    await open('/sites/1/history');
    expect(hasDot()).toBe(false);
    await move('/sites/2/history');
    expect(hasDot()).toBe(true);
    const { wait } = later();
    server.overrides.set(UNREAD, wait);
    await move('/sites/1/history');
    expect(hasDot()).toBe(false);
  });

  it('is not asked for in the full view, where nothing shows it', async () => {
    isWide = true;
    await open('/sites/1?view=full');
    await pass(3 * MINUTE);
    expect(server.count(UNREAD)).toBe(0);
    await move('/sites/1');
    expect(server.count(UNREAD)).toBe(1);
  });

  it('stays for a short time if the server cannot be reached, and is never made up', async () => {
    server.overrides.set(UNREAD, () => failure(503, 'unavailable'));
    await open('/sites/1/history');
    await pass(2 * MINUTE);
    expect(hasDot()).toBe(false);
    server.overrides.delete(UNREAD);
    server.hasNew = true;
    await pass(MINUTE);
    expect(hasDot()).toBe(true);
    server.overrides.set(UNREAD, () => failure(503, 'unavailable'));
    await pass(MINUTE + 30_000);
    expect(hasDot()).toBe(true);
    await pass(3 * MINUTE);
    expect(hasDot()).toBe(false);
    server.overrides.delete(UNREAD);
    await pass(MINUTE);
    expect(hasDot()).toBe(true);
  });
});

describe('the dot after the page has been seen', () => {
  it('goes as soon as the server knows, and not before', async () => {
    server.hasNew = true;
    const { wait, answer } = later();
    await open('/sites/1/history');
    server.overrides.set(SEEN, wait);
    await move('/sites/1/notices');
    expect(server.count(SEEN)).toBe(1);
    expect(hasDot()).toBe(true);
    answer(new Response(null, { status: 204 }));
    await pass(0);
    expect(hasDot()).toBe(false);
    expect(server.count(UNREAD)).toBe(1);
  });

  it('is not brought back by an answer from before', async () => {
    server.hasNew = true;
    await open('/sites/1/history');
    const { wait, answer } = later();
    server.overrides.set(UNREAD, wait);
    await pass(20_000);
    expect(server.count(UNREAD)).toBe(2);
    await move('/sites/1/notices');
    expect(hasDot()).toBe(false);
    answer(json({ has_new: true }));
    await pass(0);
    expect(hasDot()).toBe(false);
  });

  it('is not brought back either if the page was left before the server knew', async () => {
    server.hasNew = true;
    await open('/sites/1/history');
    const seen = later();
    const unread = later();
    server.overrides.set(SEEN, seen.wait);
    await move('/sites/1/notices');
    server.overrides.set(UNREAD, unread.wait);
    await move('/sites/1/history');
    seen.answer(new Response(null, { status: 204 }));
    await pass(0);
    unread.answer(json({ has_new: true }));
    await pass(0);
    expect(hasDot()).toBe(false);
  });

  it('does not appear for a moment when there is something new on the page', async () => {
    await open('/sites/1/notices');
    const shown: boolean[] = [];
    const look = new MutationObserver(() => shown.push(hasDot()));
    look.observe(document.body, { childList: true, subtree: true, characterData: true });
    server.hasNew = true;
    server.happened = {
      ...server.happened,
      events: [
        {
          ...{ kind: 'fault', start: '2026-12-24T02:00:00Z', end: '2026-12-24T03:01:00Z' },
          ...{ ending: 'ended', code: 101, step_s: 60, is_new: true },
        },
      ],
      seen: { events_at: '2026-12-24T03:01:00Z', readings_at: '2026-12-24T03:01:00Z' },
    };
    await pass(3 * MINUTE);
    look.disconnect();
    expect(server.count(SEEN)).toBe(2);
    expect(shown.length).toBeGreaterThan(0);
    expect(shown).not.toContain(true);
    // Elsewhere, it is asked for again.
    server.hasNew = true;
    await move('/sites/1/history');
    expect(hasDot()).toBe(true);
  });

  it('stays if the server could not be told', async () => {
    server.hasNew = true;
    server.overrides.set(SEEN, () => failure(503, 'unavailable'));
    await open('/sites/1/history');
    await move('/sites/1/notices');
    expect(hasDot()).toBe(true);
    await move('/sites/1/history');
    expect(hasDot()).toBe(true);
  });
});

it('is left through the notices on a phone, which are closed then', async () => {
  // Also for somebody with whom the home is shared.
  server.users.alice = { password: '', sites: [PARENTS] };
  await open('/sites/2');
  act(() =>
    FakeEventSource.last.send('state', {
      ...STATE,
      collector: { ...STATE.collector, connection: 'offline' },
    }),
  );
  fireEvent.click(screen.getByRole('button', { name: 'お知らせを開く' }));
  const sheet = screen.getByRole<HTMLDialogElement>('dialog', { name: 'お知らせ' });
  const close = vi.spyOn(sheet, 'close');
  const link = within(sheet).getByRole('link', { name: 'これまでのお知らせを見る' });
  fireEvent.click(link);
  expect(close).toHaveBeenCalled();
  await pass(0);
  expect(path).toBe('/sites/2/notices');
  expect(screen.queryByRole('dialog')).toBeNull();
});
