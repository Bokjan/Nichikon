import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { heading, openApp } from '../test/app';
import { FakeServer, HOME, json, later } from '../test/server';
import { watchInstall } from './install';
import { registerWorker } from './register';
import { hearVersion } from './version';

let server: FakeServer;
/** jsdom cannot load a page again, and does not let its function be replaced. */
const reload = vi.hoisted(() => vi.fn());
vi.mock('../reload', async (original) => {
  const module = await original<typeof import('../reload')>();
  return { ...module, reloadForUpdate: () => module.reloadForUpdate(reload) };
});

/** What the server says with its next answers. */
const tell = (version: string) =>
  act(() => hearVersion(new Response(null, { headers: { 'Nichikon-Page-Version': version } })));
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

function setPage(version: string) {
  document.head.innerHTML = `<meta name="version" content="${version}">`;
}

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
  sessionStorage.clear();
  setPage('one');
  tell('one');
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  cleanup();
  document.head.innerHTML = '';
  reload.mockReset();
});

describe('after an update of the server', () => {
  const notice = () => screen.queryByText(/サーバーが更新されました/);

  it.each([
    ['現在', '/sites/1', /自宅/],
    ['履歴', '/sites/1/history/day/2026-12-20', /自宅/],
  ])('「%s」 is loaded again, once nothing is touched', async (_, path, title) => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp(path);
    await screen.findByRole('heading', { level: 1, name: title });
    await pass(60_000);
    expect(reload).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: 'a' });
    tell('two');
    await pass(9000);
    fireEvent.wheel(window);
    await pass(9000);
    expect(reload).not.toHaveBeenCalled();
    expect(notice()).toBeNull();
    await pass(3000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('does not do it for ever if the old page comes again, and tells the user', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    tell('two');
    await pass(9 * 60_000);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(notice()).not.toBeNull();
    // Nothing can be typed here.
    expect(notice()?.textContent).not.toContain('入力した');
    await pass(2 * 60_000);
    expect(reload).toHaveBeenCalledTimes(2);
  });

  it('waits while a question or a menu is open', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    fireEvent.click(screen.getByRole('button', { name: 'メニュー' }));
    tell('two');
    await pass(60_000);
    expect(reload).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: '閉じる' }));
    await pass(2000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('leaves a form alone, says so, and loads the next screen anew', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/account/password');
    await heading('パスワードの変更');
    const field = screen.getByLabelText<HTMLInputElement>('現在のパスワード');
    fireEvent.change(field, { target: { value: 'half' } });
    expect(notice()).toBeNull();
    tell('two');
    expect(notice()?.textContent).toContain('入力した内容');
    expect(screen.getByRole('button', { name: '再読み込み' })).toBeDefined();
    await pass(30 * 60_000);
    expect(field.value).toBe('half');
    expect(reload).not.toHaveBeenCalled();
    // Without waiting, although something has just been touched.
    fireEvent.pointerDown(window);
    const [link] = screen.getAllByRole('link', { name: '現在' });
    fireEvent.click(link as HTMLElement);
    await heading('自宅');
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('forgets it if the server goes back to the version of the page', async () => {
    openApp('/account');
    await heading('アカウント');
    tell('two');
    expect(notice()).not.toBeNull();
    tell('one');
    expect(notice()).toBeNull();
  });

  it('is learnt from any answer', async () => {
    openApp('/account');
    await heading('アカウント');
    server.overrides.set('GET /api/v1/account', () => {
      const answer = json({ username: 'alice', is_admin: false });
      answer.headers.set('Nichikon-Page-Version', 'two');
      return answer;
    });
    act(() => void document.dispatchEvent(new Event('visibilitychange')));
    await waitFor(() => expect(notice()).not.toBeNull());
  });

  it('says nothing without a version, as during development', async () => {
    document.head.innerHTML = '';
    openApp('/account');
    await heading('アカウント');
    tell('two');
    act(() => hearVersion(new Response(null)));
    expect(notice()).toBeNull();
  });
});

describe('the hint to install the program', () => {
  let stop: () => void;
  const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15';
  const MAC = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15';
  const hint = () => screen.queryByRole('heading', { name: 'アプリとして使う' });

  function setBrowser({ agent = '', isSecure = true, isStandalone = false, touches = 0 }) {
    vi.stubGlobal('isSecureContext', isSecure);
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: isStandalone && query === '(display-mode: standalone)',
      addEventListener() {},
      removeEventListener() {},
    }));
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(agent);
    Object.defineProperty(navigator, 'maxTouchPoints', { value: touches, configurable: true });
  }

  function offer() {
    const event = new Event('beforeinstallprompt', { cancelable: true });
    const prompt = vi.fn(async () => ({}));
    act(() => void window.dispatchEvent(Object.assign(event, { prompt })));
    return { prompt, event };
  }

  async function open() {
    const app = openApp('/account');
    await heading('アカウント');
    return app;
  }

  beforeEach(() => {
    stop = watchInstall();
  });
  afterEach(() => stop());

  it('has a button where the browser offers it, and goes with it', async () => {
    setBrowser({});
    const { prompt, event } = offer();
    // The browser shows nothing by itself.
    expect(event.defaultPrevented).toBe(true);
    const { user } = await open();
    expect(hint()).not.toBeNull();
    await user.click(screen.getByRole('button', { name: '追加する' }));
    expect(prompt).toHaveBeenCalledTimes(1);
    // It cannot be used twice. If the user has said no, the browser may offer it again.
    await waitFor(() => expect(hint()).toBeNull());
    offer();
    expect(hint()).not.toBeNull();
    act(() => void window.dispatchEvent(new Event('appinstalled')));
    expect(hint()).toBeNull();
  });

  it.each([
    ['an iPhone', { agent: IPHONE }],
    ['an iPad, which says that it is a Mac', { agent: MAC, touches: 5 }],
  ])('says in words how it is done on %s', async (_, browser) => {
    setBrowser(browser);
    await open();
    expect(hint()).not.toBeNull();
    expect(screen.getByText(/「ホーム画面に追加」を選びます/)).toBeDefined();
    expect(screen.queryByRole('button', { name: '追加する' })).toBeNull();
  });

  it.each([
    ['in a browser that cannot do it', { agent: MAC }],
    ['without HTTPS', { agent: IPHONE, isSecure: false }],
    ['if it is installed', { agent: IPHONE, isStandalone: true }],
  ])('is not there %s', async (_, browser) => {
    setBrowser(browser);
    await open();
    expect(hint()).toBeNull();
  });

  it('is gone for good once it has been dismissed', async () => {
    setBrowser({ agent: IPHONE });
    const { user } = await open();
    await user.click(screen.getByRole('button', { name: 'この案内を表示しない' }));
    expect(hint()).toBeNull();
    cleanup();
    stop();
    stop = watchInstall();
    offer();
    await open();
    expect(hint()).toBeNull();
  });

  it('can be dismissed if nothing can be stored', async () => {
    setBrowser({ agent: IPHONE });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('forbidden');
    });
    const { user } = await open();
    await user.click(screen.getByRole('button', { name: 'この案内を表示しない' }));
    expect(hint()).toBeNull();
  });

  it('leaves a button to load the page again only where the browser has none', async () => {
    setBrowser({ isStandalone: true });
    await open();
    const name = '画面を再読み込み';
    expect(screen.getAllByRole('button', { name }).length).toBeGreaterThan(0);
    cleanup();
    setBrowser({});
    await open();
    expect(screen.queryByRole('button', { name })).toBeNull();
  });
});

describe('the service worker', () => {
  const update = vi.fn(async () => {});
  const register = vi.fn(async () => ({ update }));

  function setBrowser(isSecure: boolean, hasWorkers: boolean) {
    register.mockClear();
    vi.stubGlobal('isSecureContext', isSecure);
    vi.stubGlobal('navigator', hasWorkers ? { serviceWorker: { register } } : {});
  }

  it.each([
    ['is registered', true, true, true, 1],
    ['is not there without HTTPS', false, true, true, 0],
    ['is not there in a browser without it', true, false, true, 0],
    ['is not there during development', true, true, false, 0],
  ])('%s', (_, isSecure, hasWorkers, isBuilt, times) => {
    setBrowser(isSecure, hasWorkers);
    registerWorker(isBuilt);
    expect(register).toHaveBeenCalledTimes(times);
    if (times) expect(register).toHaveBeenCalledWith('/sw.js');
  });

  it('is looked for anew each time, and does without if that is forbidden', async () => {
    setBrowser(true, true);
    registerWorker(true);
    await waitFor(() => expect(update).toHaveBeenCalledTimes(1));
    register.mockRejectedValueOnce(new Error('forbidden'));
    registerWorker(true);
    await act(async () => {});
    expect(update).toHaveBeenCalledTimes(1);
  });

  it('comes after everything that the page needs', () => {
    setBrowser(true, true);
    const state = vi.spyOn(document, 'readyState', 'get').mockReturnValue('interactive');
    registerWorker(true);
    expect(register).not.toHaveBeenCalled();
    window.dispatchEvent(new Event('load'));
    expect(register).toHaveBeenCalledTimes(1);
    state.mockRestore();
  });
});

describe('without a connection', () => {
  it('there is the name of the program and the reason, and it goes on by itself', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const offline = () => Promise.reject(new TypeError('no network'));
    server.overrides.set('GET /api/v1/account', offline);
    openApp('/sites/1');
    await heading('表示できません');
    const main = within(screen.getByRole('main'));
    expect(main.getByText('Nichikon')).toBeDefined();
    expect(main.getByText(/サーバーに接続できません/).textContent).toContain('自動で表示します');
    // Nothing tells who has been here, or which homes there are.
    expect(document.body.textContent).not.toMatch(/alice|自宅|kW/);
    server.overrides.clear();
    act(() => void window.dispatchEvent(new Event('online')));
    await heading(HOME.name);
  });
});

describe('the licences', () => {
  const FILE = 'GET /licenses.txt';

  it('are a screen of the program, with the way back', async () => {
    server.overrides.set(
      FILE,
      () =>
        new Response('MIT License', { headers: { 'Content-Type': 'text/plain; charset=utf-8' } }),
    );
    const { user, path } = openApp('/account');
    await heading('アカウント');
    await user.click(screen.getAllByRole('link', { name: 'ライセンス' })[0] as HTMLElement);
    await heading('ライセンス');
    expect(path()).toBe('/licenses');
    expect(screen.getByText('MIT License')).toBeDefined();
    expect(screen.getAllByRole('link', { name: '現在' }).length).toBeGreaterThan(0);
  });

  it('can be asked for again', async () => {
    // `pnpm dev` answers with the page.
    const page = () => new Response('<html>', { headers: { 'Content-Type': 'text/html' } });
    const answer = later();
    server.overrides.set(FILE, page);
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/licenses');
    await pass(10_000);
    await heading('ライセンスを表示できません');
    server.overrides.set(FILE, answer.wait);
    fireEvent.click(screen.getByRole('button', { name: 'もう一度試す' }));
    answer.answer(new Response('ISC', { headers: { 'Content-Type': 'text/plain' } }));
    await screen.findByText('ISC');
  });
});
