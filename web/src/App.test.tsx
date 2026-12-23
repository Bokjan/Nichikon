import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { StrictMode } from 'react';
import { MemoryRouter, useLocation } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from './App';
import type { LiveState } from './api/client';
import { SessionStore } from './session/store';
import { FakeEventSource, reading, STATE } from './test/eventSource';
import { setVisibility } from './test/page';
import { FakeServer, failure, HOME, json, later } from './test/server';

let server: FakeServer;
let store: SessionStore;

beforeEach(() => {
  server = new FakeServer();
  store = new SessionStore();
});

function Address() {
  const { pathname, search, hash } = useLocation();
  return <div data-testid="address">{pathname + search + hash}</div>;
}

function open(path: string, advanceTimers = (_time: number) => {}) {
  render(
    <StrictMode>
      <MemoryRouter initialEntries={[path]}>
        <App store={store} />
        <Address />
      </MemoryRouter>
    </StrictMode>,
  );
  return userEvent.setup({ advanceTimers });
}

const address = () => screen.getByTestId('address').textContent;
const heading = (name: string) => screen.findByRole('heading', { level: 1, name });
/** Both arrangements are in the document, and CSS shows one of them. */
const sidebar = () => screen.getByText('家', { selector: 'h2' }).closest('nav') as HTMLElement;
const logoutButton = () => screen.getAllByRole('button', { name: 'ログアウト' })[0] as HTMLElement;

async function login(user: ReturnType<typeof userEvent.setup>, name: string, password: string) {
  await user.type(await screen.findByLabelText('ユーザー名'), name);
  await user.type(screen.getByLabelText('パスワード'), password);
  await user.click(screen.getByRole('button', { name: 'ログイン' }));
}

describe('the start', () => {
  it('shows nothing of the program until it is known who is logged in', async () => {
    const account = later();
    server.overrides.set('GET /api/v1/account', account.wait);
    open('/sites/1');
    expect(screen.getByRole('status').textContent).toBe('読み込んでいます…');
    expect(address()).toBe('/sites/1');
    expect(FakeEventSource.all).toHaveLength(0);
    account.answer(failure(401, 'unauthenticated'));
    await heading('ログイン');
    expect(address()).toBe('/login');
    expect(server.requests).not.toContain('GET /api/v1/sites');
  });

  it('says that the server cannot be reached, and goes on when it can', async () => {
    server.user = 'alice';
    server.overrides.set('GET /api/v1/account', () => failure(503, 'unavailable'));
    const user = open('/sites/2');
    await heading('表示できません');
    expect(screen.getByText(/混み合っています/)).toBeDefined();
    server.overrides.clear();
    await user.click(screen.getByRole('button', { name: 'もう一度試す' }));
    await heading('実家');
    expect(address()).toBe('/sites/2');
  });

  it('tries again by itself, 10 seconds after each failure or when the network returns', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    server.user = 'alice';
    server.overrides.set('GET /api/v1/account', () => failure(503, 'unavailable'));
    open('/sites/2');
    await heading('表示できません');
    const count = () => server.count('GET /api/v1/account');
    for (let i = 0; i < 2; i++) {
      const before = count();
      await act(() => vi.advanceTimersByTimeAsync(9000));
      expect(count()).toBe(before);
      await act(() => vi.advanceTimersByTimeAsync(1500));
      expect(count()).toBe(before + 1);
    }
    server.overrides.clear();
    await act(async () => window.dispatchEvent(new Event('online')));
    await heading('実家');
  });

  it('leads from the login to the first screen if somebody is logged in', async () => {
    server.user = 'alice';
    open('/login');
    await heading('自宅');
    expect(address()).toBe('/sites/1');
  });
});

describe('the login', () => {
  it('returns to the address that was asked for', async () => {
    const user = open('/sites/2?a=b#c');
    await login(user, 'alice', 'secret');
    const title = await heading('実家');
    expect(address()).toBe('/sites/2?a=b#c');
    expect(document.title).toBe('実家 - Nichikon');
    await waitFor(() => expect(document.activeElement).toBe(title));
  });

  it('does not lead to another host', async () => {
    const user = open('//evil.example/sites/1');
    await login(user, 'alice', 'secret');
    await heading('自宅');
    expect(address()).toBe('/sites/1');
  });

  it('has fields that password managers recognize', async () => {
    open('/login');
    const name = await screen.findByLabelText('ユーザー名');
    expect(name.getAttribute('autocomplete')).toBe('username');
    const password = screen.getByLabelText('パスワード');
    expect(password.getAttribute('autocomplete')).toBe('current-password');
    expect(password.getAttribute('type')).toBe('password');
    expect(password.closest('form')?.method).toBe('post');
  });

  it('says what is wrong and keeps the name', async () => {
    const user = open('/login');
    await login(user, 'alice', 'wrong');
    const alert = await screen.findByRole('alert');
    await waitFor(() => expect(alert.textContent).toBe('ユーザー名またはパスワードが違います。'));
    const name = screen.getByLabelText<HTMLInputElement>('ユーザー名');
    expect(name.value).toBe('alice');
    // Selected, so that the next attempt replaces it.
    expect(document.activeElement).toBe(screen.getByLabelText('パスワード'));
    await user.keyboard('secret{Enter}');
    await heading('自宅');
  });

  it.each([
    [() => failure(429, 'too_many_attempts', { 'Retry-After': '61' }), /2 分後に/],
    [() => failure(503, 'unavailable'), /混み合っています/],
    [() => Promise.reject(new TypeError('Failed to fetch')), /接続できません/],
    [() => new Response('<html>', { status: 502 }), /正しい応答がありません/],
  ])('explains other failures', async (answer, text) => {
    server.overrides.set('POST /api/v1/auth/login', answer);
    const user = open('/login');
    await login(user, 'alice', 'secret');
    await waitFor(() => expect(screen.getByRole('alert').textContent).toMatch(text));
    expect(screen.getByRole<HTMLButtonElement>('button').disabled).toBe(false);
  });

  it('is sent once, however often the button is pressed', async () => {
    const answer = later();
    server.overrides.set('POST /api/v1/auth/login', answer.wait);
    const user = open('/login');
    await login(user, 'alice', 'secret');
    const button = screen.getByRole<HTMLButtonElement>('button', { name: 'ログインしています…' });
    expect(button.disabled).toBe(true);
    await user.click(button);
    await user.type(screen.getByLabelText('パスワード'), '{Enter}');
    await act(async () => button.form?.requestSubmit());
    expect(server.count('POST /api/v1/auth/login')).toBe(1);
    expect(button.disabled).toBe(true);
    server.user = 'alice';
    answer.answer(json({ username: 'alice', is_admin: false }));
    await heading('自宅');
  });
});

describe('the homes', () => {
  beforeEach(() => {
    server.user = 'alice';
  });

  it('begin with the one that was used last', async () => {
    localStorage.setItem('nichikon.site', '2');
    open('/');
    await heading('実家');
    expect(address()).toBe('/sites/2');
  });

  it('begin with the first one if the last one is not there any more', async () => {
    localStorage.setItem('nichikon.site', '99');
    open('/');
    await heading('自宅');
  });

  it('are switched with the list, and the last one is remembered', async () => {
    const user = open('/');
    await heading('自宅');
    FakeEventSource.last.send('state', STATE);
    FakeEventSource.last.send('reading', reading({ soc_percent: 77 }));
    await screen.findByText('77 %');

    await user.click(within(sidebar()).getByRole('link', { name: /実家/ }));
    const title = await heading('実家');
    expect(address()).toBe('/sites/2');
    expect(document.activeElement).toBe(title);
    expect(document.title).toBe('実家 - Nichikon');
    expect(screen.queryByText('77 %')).toBeNull();
    expect(FakeEventSource.open.map((source) => source.url)).toEqual(['/api/v1/sites/2/live']);
    expect(localStorage.getItem('nichikon.site')).toBe('2');
  });

  it('are switched on a phone with the name at the top', async () => {
    const user = open('/');
    await heading('自宅');
    await user.click(screen.getByRole('button', { name: '自宅、家を切り替える' }));
    const sheet = screen.getByRole('dialog', { name: '家の切り替え' });
    const current = within(sheet).getByRole('link', { current: 'page' });
    expect(current.textContent).toContain('自宅');
    await user.click(within(sheet).getByRole('link', { name: /実家/ }));
    await heading('実家');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('are marked if they belong to somebody else', async () => {
    open('/sites/1');
    await heading('自宅');
    const names = within(sidebar()).getAllByRole('link');
    expect(names.map((link) => link.textContent)).toEqual(['自宅 ', '実家 共有']);
  });

  it('have no switcher if there is only one', async () => {
    server.user = 'bob';
    open('/');
    await heading('別荘');
    expect(screen.queryByRole('button', { name: /切り替える/ })).toBeNull();
    expect(screen.queryByText('家', { selector: 'h2' })).toBeNull();
    expect(screen.getByRole('button', { name: 'メニュー' })).toBeDefined();
  });

  it('can be missing altogether', async () => {
    server.users.bob = { password: 'hidden', sites: [] };
    server.user = 'bob';
    open('/');
    await heading('表示できる家がありません');
    expect(screen.queryByRole('navigation')).toBeNull();
  });

  describe('whose list does not come', () => {
    beforeEach(() => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      server.overrides.set('GET /api/v1/sites', () => failure(500, 'internal'));
    });
    const title = '家の一覧を表示できません';

    it('are asked for again with the button', async () => {
      const user = open('/', vi.advanceTimersByTime);
      await act(() => vi.advanceTimersByTimeAsync(1000));
      await heading(title);
      server.overrides.clear();
      await user.click(screen.getByRole('button', { name: 'もう一度試す' }));
      await heading('自宅');
    });

    it('appear by themselves later on', async () => {
      open('/');
      await act(() => vi.advanceTimersByTimeAsync(60_000));
      // The message stays while it tries.
      const message = await heading(title);
      await act(() => vi.advanceTimersByTimeAsync(20_000));
      expect(message.isConnected).toBe(true);
      server.overrides.clear();
      await act(() => vi.advanceTimersByTimeAsync(10_000));
      await heading('自宅');
    });
  });
});

describe('what does not exist', () => {
  beforeEach(() => {
    server.user = 'alice';
  });

  it.each(['/sites/99', '/sites/01', '/sites/abc'])('has a way back: %s', async (path) => {
    const user = open(path);
    await heading('家が見つかりません');
    expect(FakeEventSource.all).toHaveLength(0);
    await user.click(screen.getByRole('link', { name: '最初の画面へ' }));
    await heading('自宅');
  });

  it.each(['/nothing', '/sites', '/sites/1/more'])('is a page of its own: %s', async (path) => {
    open(path);
    await heading('ページが見つかりません');
    expect(document.title).toBe('ページが見つかりません - Nichikon');
  });

  it('includes a home that is not shared any more', async () => {
    const user = open('/sites/2');
    await heading('実家');
    server.users.alice = { password: 'secret', sites: [HOME] };
    act(() => FakeEventSource.last.refuse());
    await heading('家が見つかりません');
    // Without a new list, the link would lead back to the same home.
    await waitFor(() => expect(screen.queryByText('実家')).toBeNull());
    await user.click(screen.getByRole('link', { name: '最初の画面へ' }));
    await heading('自宅');
    expect(FakeEventSource.open.map((source) => source.url)).toEqual(['/api/v1/sites/1/live']);
  });
});

describe('the end of a session', () => {
  beforeEach(() => {
    server.user = 'alice';
  });

  it('ends everything else before the logout is sent', async () => {
    const user = open('/sites/1');
    await heading('自宅');
    // Still under way: the reason why the stream was refused.
    server.overrides.set('GET /api/v1/sites/1/current', later().wait);
    act(() => FakeEventSource.last.refuse());
    let openAtLogout = -1;
    let abortedAtLogout: string[] = [];
    server.overrides.set('POST /api/v1/auth/logout', () => {
      openAtLogout = FakeEventSource.open.length;
      abortedAtLogout = [...server.aborted];
      return new Response(null, { status: 204 });
    });
    await user.click(logoutButton());
    await heading('ログイン');
    expect(openAtLogout).toBe(0);
    expect(abortedAtLogout).toContain('GET /api/v1/sites/1/current');
    expect(screen.queryByText(/状態が終了しました/)).toBeNull();
  });

  it('closes the stream before the logout is sent', async () => {
    const user = open('/sites/1');
    await heading('自宅');
    expect(FakeEventSource.open).toHaveLength(1);
    let openAtLogout = -1;
    server.overrides.set('POST /api/v1/auth/logout', () => {
      openAtLogout = FakeEventSource.open.length;
      return new Response(null, { status: 204 });
    });
    await user.click(logoutButton());
    await heading('ログイン');
    expect(openAtLogout).toBe(0);
  });

  it('leaves nothing for the next user', async () => {
    const user = open('/sites/2');
    await heading('実家');
    FakeEventSource.last.send('reading', reading({ soc_percent: 77 }));
    await screen.findByText('77 %');
    await user.click(logoutButton());

    // The answer is held back, so that old data would be seen.
    const sites = later();
    server.overrides.set('GET /api/v1/sites', sites.wait);
    await login(user, 'bob', 'hidden');
    await waitFor(() => expect(address()).toBe('/'));
    expect(screen.getAllByText('bob')).not.toHaveLength(0);
    for (const old of ['alice', '自宅', '実家', '77 %']) expect(screen.queryByText(old)).toBeNull();
    sites.answer(json({ sites: server.users.bob?.sites }));
    await heading('別荘');
  });

  it('leads to the login when a request is refused, and back afterwards', async () => {
    const user = open('/sites/2');
    await heading('実家');
    server.user = null;
    act(() => FakeEventSource.last.refuse());
    await heading('ログイン');
    expect(screen.getByText(/状態が終了しました/)).toBeDefined();
    expect(FakeEventSource.open).toHaveLength(0);
    await login(user, 'alice', 'secret');
    await heading('実家');
  });

  it('says so if the logout has failed', async () => {
    const user = open('/sites/1');
    await heading('自宅');
    server.overrides.set('POST /api/v1/auth/logout', () => failure(503, 'unavailable'));
    await user.click(logoutButton());
    await heading('ログアウトできませんでした');
    expect(FakeEventSource.open).toHaveLength(0);
    // Nobody has asked for this.
    await act(async () => {
      setVisibility('visible');
      await store.check();
    });
    await heading('ログアウトできませんでした');
    await user.click(screen.getByRole('button', { name: '元の画面に戻る' }));
    await heading('自宅');

    await user.click(logoutButton());
    server.overrides.clear();
    await user.click(await screen.findByRole('button', { name: 'もう一度ログアウト' }));
    await heading('ログイン');
  });
});

describe('another tab', () => {
  beforeEach(() => {
    server.user = 'alice';
  });

  it('that has logged in as somebody else changes this one when it is shown', async () => {
    open('/sites/2');
    await heading('実家');
    setVisibility('hidden');
    server.user = 'bob';
    act(() => setVisibility('visible'));
    await heading('家が見つかりません');
    for (const old of ['alice', '自宅', '実家']) expect(screen.queryByText(old)).toBeNull();
  });

  it('that has logged out or in tells the others at once', async () => {
    open('/sites/1');
    await heading('自宅');
    const other = new SessionStore();
    const stop = other.start();
    await waitFor(() => expect(other.getState().kind).toBe('in'));
    await act(() => other.logout());
    await heading('ログイン');
    await act(() => other.login('bob', 'hidden'));
    await waitFor(() => expect(screen.getAllByText('bob')).not.toHaveLength(0));
    stop();
  });

  it('does not disturb what is typed into the login form', async () => {
    server.user = null;
    const user = open('/login');
    await user.type(await screen.findByLabelText('ユーザー名'), 'ali');
    for (const answer of [
      () => failure(401, 'unauthenticated'),
      () => failure(503, 'unavailable'),
    ]) {
      server.overrides.set('GET /api/v1/account', answer);
      await act(async () => {
        setVisibility('hidden');
        setVisibility('visible');
        await store.check();
      });
      expect(screen.getByLabelText<HTMLInputElement>('ユーザー名').value).toBe('ali');
    }
  });
});

describe('the newest values', () => {
  beforeEach(() => {
    server.user = 'alice';
  });

  it('are shown as they arrive', async () => {
    open('/sites/1');
    await heading('自宅');
    act(() => {
      FakeEventSource.last.send('state', STATE);
      FakeEventSource.last.send('reading', reading());
    });
    expect(screen.getByText('リアルタイム')).toBeDefined();
    const rows = screen
      .getAllByRole('term')
      .map((term) => [term.textContent, term.nextElementSibling?.textContent]);
    expect(rows).toEqual([
      ['太陽光', '3.21 kW'],
      ['家庭', '1.23 kW'],
      ['買電', '0.50 kW'],
      ['充電', '2.48 kW'],
      ['残量', '56 %'],
    ]);
    expect(screen.getByText(/最終更新 12:00:00（1 秒前）/)).toBeDefined();
  });

  it('can be missing', async () => {
    open('/sites/1');
    await heading('自宅');
    act(() => FakeEventSource.last.send('state', STATE));
    expect(screen.getByText('まだ測定値がありません。')).toBeDefined();
  });

  it('are called real-time only if they are', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    open('/sites/1');
    await heading('自宅');
    const collector = (change: Partial<LiveState['collector']>) => {
      const state = { ...STATE, collector: { ...STATE.collector, ...change } };
      act(() => FakeEventSource.last.send('state', state));
    };
    const isRealTime = () => screen.queryByText('リアルタイム') !== null;
    collector({});
    expect(isRealTime(), 'without a reading').toBe(false);
    act(() => FakeEventSource.last.send('reading', reading({ age_s: 0 })));
    expect(isRealTime()).toBe(true);
    collector({ online: false });
    expect(isRealTime(), 'without the collector').toBe(false);
    collector({ device: 'not_found' });
    expect(isRealTime(), 'without the device').toBe(false);
    collector({});
    expect(isRealTime()).toBe(true);
    act(() => vi.advanceTimersByTime(12_000));
    expect(isRealTime(), 'with an old reading').toBe(false);
  });

  it('can have a time zone that the browser does not know', async () => {
    server.users.alice = { password: 'secret', sites: [{ ...HOME, timezone: 'Mars/Olympus' }] };
    open('/sites/1');
    await heading('自宅');
    act(() => FakeEventSource.last.send('reading', reading()));
    expect(screen.getByText(/最終更新 3:00:00 UTC/)).toBeDefined();
  });
});

describe('a mistake in a screen', () => {
  it('leaves the navigation, which leads out of it', async () => {
    server.user = 'alice';
    // React and the boundary both write it to the console.
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const user = open('/sites/1');
    await heading('自宅');
    act(() => FakeEventSource.last.send('reading', reading({ ts: 'not a time' })));
    await heading('表示中に問題が起きました');
    expect(screen.getByRole('button', { name: '再読み込み' })).toBeDefined();
    expect(FakeEventSource.open).toHaveLength(0);
    await user.click(within(sidebar()).getByRole('link', { name: /実家/ }));
    await heading('実家');
  });
});

describe('a sheet', () => {
  const openSheet = async () => {
    server.user = 'alice';
    const user = open('/sites/1');
    await heading('自宅');
    const button = screen.getByRole('button', { name: 'メニュー' });
    await user.click(button);
    return { user, button, sheet: screen.getByRole('dialog', { name: 'alice' }) };
  };

  it('closes when the user points outside of it, but not inside', async () => {
    const { user, sheet } = await openSheet();
    await user.click(within(sheet).getByRole('heading'));
    expect(screen.queryByRole('dialog')).not.toBeNull();
    await user.click(sheet);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('closes when the screen becomes so wide that its button is hidden', async () => {
    const { button } = await openSheet();
    const rects = vi.spyOn(button, 'getClientRects');
    rects.mockReturnValue([{}] as unknown as DOMRectList);
    window.dispatchEvent(new Event('resize'));
    expect(screen.queryByRole('dialog')).not.toBeNull();
    rects.mockReturnValue([] as unknown as DOMRectList);
    window.dispatchEvent(new Event('resize'));
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});
