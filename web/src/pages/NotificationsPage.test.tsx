import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Site } from '../api/client';
import { sha256 } from '../notifications/encoding';
import { remember } from '../notifications/memory';
import { heading, openApp } from '../test/app';
import { FakeBrowser, SERVER_KEY } from '../test/browser';
import { setVisibility } from '../test/page';
import { FakeServer, failure, HOME, json, later, PARENTS } from '../test/server';

const PATH = '/account/notifications';
const STATE = 'GET /api/v1/account/push-subscription';
const REGISTER = 'PUT /api/v1/account/push-subscription';
const TEST = 'POST /api/v1/account/push-subscription/test';
const WISHES = 'GET /api/v1/sites/1/notifications';
const SAVE = 'PUT /api/v1/sites/1/notifications';

let server: FakeServer;
let browser: FakeBrowser;

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
  server.serverKey = SERVER_KEY;
  browser = new FakeBrowser();
});

afterEach(() => {
  // Still needs it.
  cleanup();
  browser.remove();
});

async function open() {
  const app = openApp(PATH);
  await heading('通知');
  return app;
}

/** As if it had been turned on before. */
function setOn() {
  browser.permission = 'granted';
  server.pushAddresses = [browser.subscribe()];
}

const card = () => within(screen.getByRole('region', { name: 'この端末' }));
const LABEL = '通知を受け取る';
const deviceSwitch = () => card().findByRole('switch', { name: LABEL });
const isOn = (element: HTMLElement) => element.getAttribute('aria-checked') === 'true';
const text = () => card().getAllByRole('status')[0]?.textContent;
const trouble = () => card().getAllByRole('alert')[0]?.textContent;
const waitForText = (part: string | RegExp) => waitFor(() => expect(text()).toMatch(part));

describe('this device', () => {
  it('can be turned on and off', async () => {
    const { user } = await open();
    const element = await deviceSwitch();
    expect(isOn(element)).toBe(false);
    expect(element.textContent).toContain('オフ');
    expect(text()).toContain('許可を求めます');
    // Only on request.
    expect(browser.calls).toEqual([]);
    await user.click(element);
    await waitForText('この端末に送る設定になっています');
    expect(isOn(element)).toBe(true);
    expect(element.textContent).toContain('オン');
    expect(server.pushAddresses).toEqual([browser.subscription?.address]);
    expect(document.activeElement).toBe(element);

    await user.keyboard(' ');
    // The permission stays, so nobody is asked again.
    await waitForText(/^オンにすると、この端末で通知を受け取れます。$/);
    expect(isOn(element)).toBe(false);
    expect([server.pushAddresses, browser.subscription]).toEqual([[], null]);
    expect(document.activeElement).toBe(element);
  });

  it('asks for the permission within the press, before anything else', async () => {
    await open();
    const element = await deviceSwitch();
    server.requests.length = 0;
    let decide = (_: NotificationPermission) => {};
    browser.answer = () => new Promise((resolve) => (decide = resolve));
    // Nothing that takes any time can come before it.
    act(() => element.click());
    expect(browser.calls).toEqual(['ask']);
    expect(server.requests).toEqual([]);
    expect(text()).toBe('確認が表示されたら、通知を許可してください。');
    expect(isOn(element)).toBe(false);
    // A second press changes nothing.
    act(() => element.click());
    expect(browser.calls).toEqual(['ask']);
    await act(async () => decide('granted'));
    await waitForText('この端末に送る設定になっています');
  });

  it('says what has become of the question', async () => {
    const { user } = await open();
    const element = await deviceSwitch();
    browser.answer = () => 'default';
    await user.click(element);
    await waitFor(() => expect(trouble()).toContain('許可されなかった'));
    expect(isOn(element)).toBe(false);
    browser.answer = () => 'denied';
    await user.click(element);
    await waitForText('設定で、通知が許可されていません');
    expect(trouble()).toBe('');
    expect(element.getAttribute('aria-disabled')).toBe('true');
    // The user allows it in the settings.
    act(() => browser.setPermission('granted'));
    await waitFor(() => expect(element.getAttribute('aria-disabled')).toBeNull());
    expect(isOn(element)).toBe(false);
  });

  it.each([
    ['no_push_service', 'このブラウザでは、通知を使えません'],
    ['unknown_push_service', 'このブラウザの通知には対応していません'],
  ])('says why the server refuses it: %s', async (code, message) => {
    server.overrides.set(REGISTER, () => failure(400, code));
    const { user } = await open();
    await user.click(await deviceSwitch());
    await waitFor(() => expect(trouble()).toContain(message));
    expect(isOn(await deviceSwitch())).toBe(false);
  });

  it('is put right when the page is opened, or says that it is not', async () => {
    browser.permission = 'granted';
    await remember('alice');
    await open();
    await waitForText('この端末に送る設定になっています');
    cleanup();
    server.pushAddresses = [];
    browser.onSubscribe = () => Promise.reject(new Error('blocked'));
    await open();
    await waitForText('今は通知を受け取れません');
    expect(trouble()).toContain('通知サービスを使えなかった');
    expect(isOn(await deviceSwitch())).toBe(false);
  });

  it('never looks on while nobody knows', async () => {
    setOn();
    const answer = later();
    server.overrides.set(STATE, answer.wait);
    const { user } = await open();
    expect(card().queryByRole('switch')).toBeNull();
    expect(card().getByText('確認しています…')).toBeDefined();
    await act(async () => answer.answer(failure(503, 'unavailable')));
    await waitForText('確認できていません');
    expect(card().queryByRole('switch')).toBeNull();
    server.overrides.clear();
    await user.click(card().getByRole('button', { name: 'もう一度確認' }));
    expect(isOn(await deviceSwitch())).toBe(true);
    // The button has gone, and the focus with it.
    expect(document.activeElement?.textContent).toBe(text());
  });

  it('notices what has happened while the page was hidden, and does not trust the past for long', async () => {
    setOn();
    await open();
    const element = await deviceSwitch();
    act(() => setVisibility('hidden'));
    const answer = later();
    server.overrides.set(STATE, answer.wait);
    act(() => setVisibility('visible'));
    await waitFor(() => expect(element.textContent).toContain('確認中'), { timeout: 2000 });
    expect(text()).toBe('確認しています…');
    server.pushAddresses = [];
    await act(async () => answer.answer(failure(503, 'unavailable')));
    await waitForText('確認できていません');
  });

  it.each<[string, () => void, string]>([
    ['the server sends none', () => (server.serverKey = null), 'サーバーの管理者による設定'],
    ['there is no worker', () => (browser.hasWorker = false), 'プライベートブラウズ'],
    ['it is plain HTTP', () => vi.stubGlobal('isSecureContext', false), '「https://」'],
    [
      'the browser has none',
      () => Reflect.deleteProperty(window, 'PushManager'),
      '別のブラウザをお試しください',
    ],
  ])('has no switch if %s', async (_, happen, reason) => {
    happen();
    await open();
    await waitForText(reason);
    expect(card().queryByRole('switch')).toBeNull();
    expect(card().getByText('使えません')).toBeDefined();
    // With none at all, there is nothing to choose. Otherwise, other devices may have them.
    const homes = screen.queryByRole('region', { name: '通知する内容' });
    expect(homes === null).toBe(server.serverKey === null);
  });

  it('gives the steps for an iPhone instead of a switch', async () => {
    const phone = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X)';
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(phone);
    await open();
    await waitForText('ホーム画面に追加した「ひだまり」');
    expect(card().queryByRole('switch')).toBeNull();
    expect(card().getByText(/「ホーム画面に追加」を選びます/)).toBeDefined();
  });
});

describe('a test', () => {
  const press = async (user: Awaited<ReturnType<typeof open>>['user']) =>
    user.click(await card().findByRole('button', { name: 'テスト通知を送る' }));
  const result = () => card().getAllByRole('status')[1]?.textContent;

  it('is only offered where it can arrive', async () => {
    await open();
    await deviceSwitch();
    expect(card().queryByRole('button', { name: 'テスト通知を送る' })).toBeNull();
  });

  it.each([
    ['accepted', 'しばらく待っても表示されない場合は'],
    ['busy', '混み合っている'],
    ['refused', '受け付けなかった'],
    ['unreachable', '接続できない'],
  ] as const)('says how it went: %s', async (answer, message) => {
    setOn();
    server.testResult = answer;
    const { user } = await open();
    await press(user);
    await waitFor(() => expect(result()).toContain(message));
  });

  it('goes to this browser, and not to another one with the same login', async () => {
    setOn();
    const [own = ''] = server.pushAddresses;
    server.pushAddresses.unshift('https://push.example.com/dock');
    const { user } = await open();
    await press(user);
    const expected = [await sha256(own)];
    await waitFor(() => expect(server.tested).toEqual(expected));
  });

  it('registers the browser anew if the push service does not know it any more', async () => {
    setOn();
    const [old] = server.pushAddresses;
    server.testResult = 'ended';
    const { user } = await open();
    await press(user);
    await waitFor(() => expect(result()).toContain('設定し直しました'));
    expect(server.pushAddresses).toHaveLength(1);
    expect(server.pushAddresses).not.toContain(old);
    expect(isOn(await deviceSwitch())).toBe(true);
  });

  it('shows that it is off if that does not work', async () => {
    setOn();
    server.testResult = 'ended';
    browser.onSubscribe = () => Promise.reject(new Error('blocked'));
    const { user } = await open();
    await press(user);
    await waitForText('今は通知を受け取れません');
    expect(isOn(await deviceSwitch())).toBe(false);
    expect(document.activeElement?.textContent).toBe(text());
  });

  it('says when the next one is possible', async () => {
    setOn();
    server.overrides.set(TEST, () => failure(429, 'too_many_tests', { 'Retry-After': '61' }));
    const { user } = await open();
    await press(user);
    await waitFor(() =>
      expect(card().getAllByRole('alert')[1]?.textContent).toContain('2分後にお試しください'),
    );
  });
});

describe('the homes', () => {
  const home = async (name: string) => within(await screen.findByRole('region', { name }));
  const states = async (name: string) =>
    (await (await home(name)).findAllByRole('switch')).map(isOn);
  const FAULT = '機器に異常が発生したとき';
  const fault = async () => (await home('自宅')).findByRole('switch', { name: FAULT });
  const alertIn = async (name: string) => (await home(name)).getByRole('alert').textContent;

  it('have four kinds each, all on for an owner and off for a viewer, who is told so', async () => {
    await open();
    expect(await states('自宅')).toEqual([true, true, true, true]);
    expect(await states('実家')).toEqual([false, false, false, false]);
    const about = /最初はすべてオフ/;
    expect((await home('実家')).getByText(about)).toBeDefined();
    expect((await home('自宅')).queryByText(about)).toBeNull();
    expect(screen.getByText(/すべての端末に共通/)).toBeDefined();
  });

  it('are saved at once, each for itself', async () => {
    const { user } = await open();
    await user.click(await fault());
    await waitFor(async () => expect((await fault()).textContent).toContain('オフ'));
    expect(server.wishes.get('alice 1')).toEqual({
      ...{ fault: false, islanded: true, collector_offline: true, device_not_found: true },
    });
    expect(server.wishes.has('alice 2')).toBe(false);
  });

  it('do not claim that a change is saved before it is, and lose none that comes meanwhile', async () => {
    await open();
    const answer = later();
    server.overrides.set(SAVE, answer.wait);
    const element = await fault();
    fireEvent.click(element);
    expect(element.textContent).toContain('保存中');
    const other = (await home('自宅')).getByRole('switch', { name: '自立運転に切り替わったとき' });
    fireEvent.click(other);
    await waitFor(() => expect(server.count(SAVE)).toBe(1));
    server.overrides.clear();
    await act(async () => answer.answer(new Response(null, { status: 204 })));
    await waitFor(() => expect(other.textContent).toContain('オフ'));
    expect(server.count(SAVE)).toBe(2);
    expect(server.wishes.get('alice 1')).toMatchObject({ fault: false, islanded: false });
  });

  it('go back if the server refuses the change', async () => {
    server.overrides.set(SAVE, () => failure(500, 'internal'));
    const { user } = await open();
    await user.click(await fault());
    await waitFor(async () => expect(await alertIn('自宅')).toContain('保存できませんでした'));
    expect(isOn(await fault())).toBe(true);
    // Another attempt takes the message away.
    server.overrides.clear();
    await user.click(await fault());
    await waitFor(async () => expect((await fault()).textContent).toContain('オフ'));
    expect(await alertIn('自宅')).toBe('');
  });

  it.each([true, false])(
    'find out what is so if the answer is lost (saved: %s)',
    async (isSaved) => {
      await open();
      const element = await fault();
      server.overrides.set(SAVE, async (request) => {
        if (isSaved) server.wishes.set('alice 1', await request.json());
        throw new TypeError('no network');
      });
      const present = later();
      server.overrides.set(WISHES, present.wait);
      fireEvent.click(element);
      await waitFor(async () => expect(await alertIn('自宅')).toContain('確認できていません'));
      expect(element.textContent).toContain('確認中');
      server.overrides.delete(WISHES);
      const saved = { islanded: true, collector_offline: true, device_not_found: true };
      await act(async () => present.answer(json({ fault: !isSaved, ...saved })));
      await waitFor(() => expect(element.textContent).toContain(isSaved ? 'オフ' : 'オン'));
      const message = isSaved ? '' : '保存できませんでした';
      expect(await alertIn('自宅')).toContain(message);
      expect((await alertIn('自宅')) === '').toBe(isSaved);
    },
  );

  it('say so if the settings cannot be loaded', async () => {
    server.overrides.set(WISHES, () => failure(500, 'internal'));
    const { user } = await open();
    await waitFor(async () => expect(await alertIn('自宅')).toContain('設定を表示できません'));
    expect((await home('自宅')).queryByRole('switch')).toBeNull();
    server.overrides.clear();
    await user.click((await home('自宅')).getByRole('button', { name: 'もう一度試す' }));
    expect(await states('自宅')).toEqual([true, true, true, true]);
  });

  it('have their owner beside them if the names are the same', async () => {
    const same: Site = { ...PARENTS, name: HOME.name };
    server.users.alice = { password: '', sites: [HOME, same] };
    await open();
    expect(await states('自宅（carolさん）')).toEqual([false, false, false, false]);
    expect(await states('自宅')).toEqual([true, true, true, true]);
  });

  it('are missed by somebody who has none', async () => {
    server.users.alice = { password: '', sites: [] };
    await open();
    expect(await screen.findByText(/まだ住まいがありません/)).toBeDefined();
    expect(await deviceSwitch()).toBeDefined();
  });
});

describe('the way there', () => {
  it('is in the account, with the state of this device once it is certain', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    const row = () => screen.getByRole('link', { name: /^通知/ });
    await waitFor(() => expect(row().textContent).toBe('通知 この端末：オフ'));
    await user.click(row());
    await heading('通知');
    await user.click(await deviceSwitch());
    await waitForText('この端末に送る設定になっています');
    await user.click(within(screen.getByRole('main')).getByRole('link', { name: 'アカウント' }));
    await waitFor(() => expect(row().textContent).toBe('通知 この端末：オン'));
    server.overrides.set(STATE, () => failure(503, 'unavailable'));
    cleanup();
    openApp('/account');
    await heading('アカウント');
    await waitFor(() => expect(server.requests.at(-1)).toBe(STATE));
    expect(row().textContent).toBe('通知 ');
  });

  it('is that of the notification after a login that had expired', async () => {
    server.user = null;
    const { user, path } = openApp('/sites/1/notices');
    await heading('ログイン');
    await user.type(screen.getByLabelText('ユーザー名'), 'alice');
    await user.type(screen.getByLabelText('パスワード'), 'secret{Enter}');
    await heading('自宅のお知らせ');
    expect(path()).toBe('/sites/1/notices');
  });
});

describe('a notification that is pressed', () => {
  const path = '/sites/1/notices';
  const mayOpen = () => browser.tell({ kind: 'may_open', path });

  it.each([
    ['/', true],
    ['/sites/2', true],
    ['/sites/1/history/week', true],
    ['/sites/1/notices', true],
    ['/account', true],
    ['/licenses', true],
    // A credential or a link may be shown, or something may have been typed.
    ['/sites/1/settings/collector', false],
    ['/sites/1/settings', false],
    ['/account/password', false],
    ['/account/new-home', false],
    ['/admin', false],
  ])('may use the window at %s: %s', async (at, may) => {
    server.overrides.set('GET /licenses.txt', () => new Response('MIT'));
    openApp(at);
    await waitFor(() => screen.getByRole('heading', { level: 1 }));
    expect(await mayOpen()).toBe(may);
  });

  it('is shown there', async () => {
    const app = openApp('/sites/2');
    await heading('実家');
    await act(() => browser.tell({ kind: 'open', path }));
    await heading('自宅のお知らせ');
    expect(app.path()).toBe(path);
  });

  it('does not take away a question, or what is typed at the login', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    await user.click(await screen.findByRole('button', { name: /「実家」の共有から抜ける/ }));
    expect(await mayOpen()).toBe(false);
    cleanup();
    server.user = null;
    openApp('/');
    await heading('ログイン');
    expect(await mayOpen()).toBe(true);
    await user.type(screen.getByLabelText('ユーザー名'), 'a');
    expect(await mayOpen()).toBe(false);
  });
});
