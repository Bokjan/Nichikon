import {
  act,
  cleanup,
  fireEvent,
  renderHook,
  screen,
  waitFor,
  within,
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { heading, openApp } from '../test/app';
import { FakeServer, HOME, json, later } from '../test/server';
import { watchInstall } from './install';
import { registerWorker } from './register';
import { hearVersion } from './version';

let server: FakeServer;
/** Asked for before the page is loaded again. */
const PAGE = 'GET /';
/** jsdom cannot load a page again, and does not let its function be replaced. */
const reload = vi.hoisted(() => vi.fn());
vi.mock('../reload', async (original) => {
  const module = await original<typeof import('../reload')>();
  const reloadForUpdate = (isWanted: () => boolean) => module.reloadForUpdate(isWanted, reload);
  return { ...module, reloadForUpdate };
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
  server.overrides.set(PAGE, () => new Response(null));
  sessionStorage.clear();
  setPage('one');
  tell('one');
});

afterEach(() => {
  cleanup();
  document.head.innerHTML = '';
  reload.mockReset();
});

describe('after an update of the server', () => {
  const notice = () => screen.queryByText(/新しいバージョンがあります/);

  it('「現在」 is loaded again once nothing has been touched for five minutes', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    await pass(60_000);
    fireEvent.keyDown(window, { key: 'a' });
    tell('two');
    await pass(4.9 * 60_000);
    expect(reload).not.toHaveBeenCalled();
    expect(notice()).toBeNull();
    await pass(0.2 * 60_000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('does so on a wall as well, and finds the view without the menu again', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { entry } = openApp('/sites/1?view=full');
    await heading('自宅');
    tell('two');
    await pass(5.1 * 60_000);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(JSON.parse(entry()).search).toBe('?view=full');
  });

  it('counts from when the page was opened', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    tell('two');
    await pass(4.9 * 60_000);
    expect(reload).not.toHaveBeenCalled();
  });

  it.each(['scroll', 'focusin', 'touchmove', 'pointermove', 'pointerdown'])(
    'counts %s as a touch',
    async (name) => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      openApp('/sites/1');
      await heading('自宅');
      tell('two');
      for (let count = 0; count < 2; count++) {
        await pass(4 * 60_000);
        fireEvent(window, new Event(name));
      }
      await pass(4 * 60_000);
      expect(reload).not.toHaveBeenCalled();
      await pass(1.1 * 60_000);
      expect(reload).toHaveBeenCalledTimes(1);
    },
  );

  it.each(['/sites/1/history', '/sites/1/history/week', '/sites/1/history/day/2026-12-20'])(
    '%s is only replaced by the next period, and says so',
    async (path) => {
      vi.useFakeTimers({ shouldAdvanceTime: true });
      const { go } = openApp(path);
      await heading('自宅の履歴');
      tell('two');
      expect(notice()?.textContent).not.toContain('入力した');
      // The same period, compared with another one.
      act(() => void go(`${path}?compare=previous`));
      await pass(30 * 60_000);
      expect(reload).not.toHaveBeenCalled();
      act(() => void go('/sites/1/history/month/2026-11-01'));
      await pass(0);
      expect(reload).toHaveBeenCalledTimes(1);
    },
  );

  it.each(['/sites/1/settings', '/sites/1/setup', '/account', '/licenses'])(
    'nothing may be lost on %s, neither there nor by going there',
    async (path) => {
      server.overrides.set('GET /licenses.txt', () => new Response('MIT'));
      vi.useFakeTimers({ shouldAdvanceTime: true });
      const { go } = openApp('/sites/1');
      await heading('自宅');
      tell('two');
      act(() => void go(path));
      await pass(30 * 60_000);
      expect(reload).not.toHaveBeenCalled();
      expect(notice()?.textContent).toContain('入力中の内容');
    },
  );

  it('keeps the page while the server is away', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    let asked = 0;
    server.overrides.set(PAGE, () => {
      asked++;
      return Promise.reject(new TypeError('no network'));
    });
    tell('two');
    await pass(5.1 * 60_000);
    for (let count = 0; count < 4; count++) {
      // A proxy says so in place of the server.
      act(() => hearVersion(new Response(null, { status: 502 })));
      await pass(12_000);
    }
    expect(reload).not.toHaveBeenCalled();
    expect(notice()).toBeNull();
    // Not every second.
    expect(asked).toBeGreaterThanOrEqual(4);
    expect(asked).toBeLessThanOrEqual(6);
    server.overrides.set(PAGE, () => new Response(null));
    await pass(12_000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('tells the user if the server answers, but gives no page', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    server.overrides.set(PAGE, () => new Response(null, { status: 502 }));
    tell('two');
    await pass(5.1 * 60_000);
    const before = server.count(PAGE);
    expect(before).toBeGreaterThan(0);
    tell('two');
    await pass(11_000);
    // However often it fails: without an answer, it can be an outage.
    tell('two');
    expect(notice()).toBeNull();
    await pass(11_000);
    expect(notice()).not.toBeNull();
    // It goes on trying, also if the user has closed it.
    fireEvent.click(screen.getByRole('button', { name: '閉じる' }));
    server.overrides.set(PAGE, () => new Response(null));
    await pass(5.1 * 60_000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('counts from the beginning once there has been a page', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    const fail = () => new Response(null, { status: 502 });
    server.overrides.set(PAGE, fail);
    tell('two');
    while (server.count(PAGE) === 0) await pass(1000);
    tell('two');
    await pass(9000);
    const answer = later();
    server.overrides.set(PAGE, answer.wait);
    while (server.count(PAGE) < 3) await pass(1000);
    // Only the user has kept it from being loaded.
    fireEvent.pointerDown(window);
    await act(async () => answer.answer(new Response(null)));
    server.overrides.set(PAGE, fail);
    tell('two');
    while (server.count(PAGE) < 4) await pass(1000);
    await pass(1000);
    expect(notice()).toBeNull();
  });

  it('is not disturbed by a clock that is put back', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    fireEvent.keyDown(window, { key: 'a' });
    server.overrides.set(PAGE, () => Promise.reject(new TypeError('no network')));
    tell('two');
    vi.setSystemTime(Date.now() - 86_400_000);
    await pass(5.1 * 60_000);
    const before = server.count(PAGE);
    expect(before).toBeGreaterThan(0);
    vi.setSystemTime(Date.now() - 86_400_000);
    server.overrides.set(PAGE, () => new Response(null));
    await pass(12_000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('waits again if something is touched during the check', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    const answer = later();
    server.overrides.set(PAGE, answer.wait);
    tell('two');
    while (server.count(PAGE) === 0) await pass(1000);
    fireEvent.pointerDown(window);
    await act(async () => answer.answer(new Response(null)));
    server.overrides.set(PAGE, () => new Response(null));
    await pass(4.9 * 60_000);
    expect(reload).not.toHaveBeenCalled();
    await pass(0.2 * 60_000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('does not take away the next screen because of the one before', async () => {
    const { go } = openApp('/sites/1');
    await heading('自宅');
    const answer = later();
    server.overrides.set(PAGE, answer.wait);
    tell('two');
    act(() => void go('/sites/1/history'));
    await waitFor(() => expect(server.count(PAGE)).toBe(1));
    act(() => void go('/account/password'));
    await heading('パスワードの変更');
    await act(async () => answer.answer(new Response(null)));
    expect(reload).not.toHaveBeenCalled();
  });

  it('can be closed until the next version', async () => {
    const { user, go } = openApp('/account');
    const title = await heading('アカウント');
    tell('two');
    await user.click(screen.getByRole('button', { name: '閉じる' }));
    expect(notice()).toBeNull();
    // Not lost with the button.
    expect(document.activeElement).toBe(title);
    act(() => void go('/account/password'));
    await heading('パスワードの変更');
    expect(notice()).toBeNull();
    tell('three');
    expect(notice()).not.toBeNull();
  });

  it('can be closed for good where nothing can be remembered', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('forbidden');
    });
    openApp('/sites/1');
    await heading('自宅');
    tell('two');
    await pass(5.1 * 60_000);
    fireEvent.click(screen.getByRole('button', { name: '閉じる' }));
    await pass(20 * 60_000);
    expect(notice()).toBeNull();
    expect(reload).not.toHaveBeenCalled();
  });

  it('is not claimed before the server has said anything', async () => {
    vi.resetModules();
    const { useNewVersion } = await import('./version');
    const { result } = renderHook(() => useNewVersion());
    expect(result.current).toBeNull();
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
    await pass(7 * 60_000);
    expect(reload).toHaveBeenCalledTimes(2);
  });

  it('waits while a question or a menu is open', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/1');
    await heading('自宅');
    fireEvent.click(screen.getByRole('button', { name: /住まいを切り替える/ }));
    tell('two');
    await pass(6 * 60_000);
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
    expect(notice()?.textContent).toContain('入力中の内容');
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

  /** jsdom knows no sizes. The places of what is on the screen are given by their distance from the top. */
  const layOut = (height: number, places: (element: Element) => [number, number]) => {
    vi.stubGlobal('innerHeight', 600);
    vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(height);
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: Element,
    ) {
      const [top, bottom] = places(this);
      return { top, bottom } as DOMRect;
    });
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    return scroll;
  };
  const room = () => document.documentElement.style.getPropertyValue('--notice');

  it.each([
    ['is brought back', [450, 500], 1],
    ['stays where it is if it can be seen', [100, 150], 0],
    ['stays where it is if it is further down', [650, 700], 0],
  ])('the field with the focus %s', async (_, [top, bottom], count) => {
    openApp('/account/password');
    await heading('パスワードの変更');
    screen.getByLabelText('現在のパスワード').focus();
    const scroll = layOut(150, (element) =>
      element.matches('input') ? [top as number, bottom as number] : [400, 550],
    );
    tell('two');
    expect(notice()).not.toBeNull();
    expect(scroll).toHaveBeenCalledTimes(count);
    if (count > 0) expect(scroll).toHaveBeenCalledWith({ block: 'nearest' });
    // What gets the focus later stops above it.
    expect(room()).toBe('190px');
    tell('one');
    expect(room()).toBe('');
  });

  it('covers nothing if it would take most of a small screen', async () => {
    openApp('/account/password');
    await heading('パスワードの変更');
    screen.getByLabelText('現在のパスワード').focus();
    const scroll = layOut(241, () => [0, 600]);
    const place = () => notice()?.closest('[role="status"]')?.className;
    tell('two');
    expect(place()).toBeFalsy();
    expect(room()).toBe('0px');
    expect(scroll).not.toHaveBeenCalled();
    // The phone is turned, or the text made smaller.
    vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(240);
    act(() => void window.dispatchEvent(new Event('resize')));
    expect(place()).toBeTruthy();
    expect(room()).toBe('280px');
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
    expect(screen.getByText(/「ウェブアプリとして開く」/).textContent).toContain('オンのまま');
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
    await user.click(screen.getByRole('button', { name: '今後表示しない' }));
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
    await user.click(screen.getByRole('button', { name: '今後表示しない' }));
    expect(hint()).toBeNull();
  });

  it('leaves a button to load the page again only where the browser has none', async () => {
    setBrowser({ isStandalone: true });
    await open();
    const name = '画面を再読み込み';
    expect(screen.getAllByRole('button', { name })).toHaveLength(1);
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
    expect(main.getByText('ひだまり')).toBeDefined();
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
    await user.click(screen.getByRole('link', { name: 'ライセンス' }));
    await heading('ライセンス');
    expect(path()).toBe('/licenses');
    expect(screen.getByText('MIT License')).toBeDefined();
    // Where data is from. These open beside the program, and do not say from where.
    const outside = screen
      .getAllByRole<HTMLAnchorElement>('link')
      .filter(({ origin }) => origin !== location.origin);
    expect(outside.map(({ textContent }) => textContent)).toEqual([
      ...['Open-Meteo', 'CC BY 4.0'],
      ...['気象庁', '気象庁ホームページの利用規約'],
      ...['GeoNames', 'CC BY 4.0'],
    ]);
    for (const { target, rel } of outside) {
      expect([target, rel]).toEqual(['_blank', 'noopener noreferrer']);
    }
    // They belong to the account.
    for (const link of screen.getAllByRole('link', { name: 'alice アカウント' })) {
      expect(link.getAttribute('aria-current')).toBe('page');
    }
    await user.click(screen.getByRole('link', { name: 'アカウント' }));
    await heading('アカウント');
  });

  it('can be asked for again', async () => {
    // `pnpm dev` answers with the page.
    const page = () => new Response('<html>', { headers: { 'Content-Type': 'text/html' } });
    const answer = later();
    server.overrides.set(FILE, page);
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/licenses');
    await pass(10_000);
    await heading('ライセンス');
    expect(
      screen.getByRole('heading', { name: 'ソフトウェアのライセンスを表示できません' }),
    ).toBeDefined();
    // Where data is from does not depend on the file.
    expect(screen.getByRole('link', { name: 'GeoNames' })).toBeDefined();
    server.overrides.set(FILE, answer.wait);
    fireEvent.click(screen.getByRole('button', { name: 'もう一度試す' }));
    answer.answer(new Response('ISC', { headers: { 'Content-Type': 'text/plain' } }));
    await screen.findByText('ISC');
  });
});
