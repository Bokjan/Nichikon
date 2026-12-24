import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { SiteSettings } from '../api/client';
import { heading, openApp } from '../test/app';
import { FakeEventSource, STATE } from '../test/eventSource';
import { setVisibility } from '../test/page';
import {
  credentialOf,
  FakeServer,
  failure,
  HOME,
  invitationOf,
  later,
  PARENTS,
  settingsOf,
} from '../test/server';

const SITES = 'GET /api/v1/sites';
const ADD = 'POST /api/v1/sites';
const SETTINGS = 'GET /api/v1/sites/1/settings';
const ISSUE = 'POST /api/v1/sites/1/collectors';
const DEVICE = {
  id: 5,
  product_code: 'MADE-UP',
  serial_number: 'MADE-UP-0001',
  bound_at: '2026-12-01T00:00:00Z',
  has_reading: false,
};
const READ = { ...DEVICE, has_reading: true };
const OTHER = {
  key: 'a1',
  product_code: 'NEW-MODEL',
  serial_number: 'MADE-UP-0002',
  was_registered: false,
  registration: 'possible',
} as const;
const ONLINE = credentialOf({
  connection: 'online',
  device: 'found',
  version: '0.1.0',
  last_seen_at: '2026-12-24T00:00:00Z',
});

let server: FakeServer;

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
});

const main = () => within(screen.getByRole('main'));
const button = (name: string | RegExp) => main().getByRole<HTMLButtonElement>('button', { name });
const field = (label: string) => screen.getByLabelText<HTMLInputElement>(label);
const text = () => screen.getByRole('main').textContent ?? '';
const alerts = () =>
  main()
    .getAllByRole('alert')
    .map((alert) => alert.textContent)
    .join('');
const set = (settings: Partial<SiteSettings>) => {
  server.settings = settings;
};
/** Lets the pages ask again. */
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

describe('adding a home', () => {
  /** With the screen from which it was opened behind it. */
  const open = async () => {
    const app = openApp('/');
    await waitFor(() => expect(app.path()).toBe('/sites/1'));
    await heading('自宅');
    act(() => void app.go('/account/new-home'));
    await heading('住まいを追加');
    return app;
  };

  it('is where somebody without a home is led', async () => {
    server.users.alice = { password: '', sites: [] };
    const { user, path } = openApp('/');
    await heading('表示できる住まいがありません');
    await user.click(screen.getByRole('link', { name: '住まいを追加' }));
    await heading('住まいを追加');
    expect(path()).toBe('/account/new-home');
  });

  it('is reached from the account', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    const link = () => main().getByRole('link', { name: /^住まいを追加/ });
    await user.click(link());
    await heading('住まいを追加');
    await user.click(main().getByRole('link', { name: 'アカウント' }));
    await heading('アカウント');
    expect(document.activeElement).toBe(link());
  });

  it('leads to the steps, and the home is in the list at once', async () => {
    const { user, path, back } = await open();
    await user.type(field('住まいの名前'), ' 別荘　');
    const lists = server.count(SITES);
    await user.click(button('追加して次へ'));
    await heading('別荘の準備');
    expect(path()).toBe('/sites/12/settings/setup');
    expect(server.changes).toEqual([{ name: ADD, body: { name: '別荘', timezone: 'Asia/Tokyo' } }]);
    expect(server.count(SITES)).toBe(lists);
    expect(screen.getAllByRole('link', { name: /別荘/ }).length).toBeGreaterThan(0);
    // Not to a form that would add it once more.
    act(() => back());
    await waitFor(() => expect(path()).not.toBe('/sites/12/settings/setup'));
    expect(path()).toBe('/sites/1');
  });

  it('is not undone by a list that was asked for before', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user } = await open();
    const list = later();
    server.overrides.set(SITES, list.wait);
    await pass(60_000);
    await user.type(field('住まいの名前'), '別荘{Enter}');
    await heading('別荘の準備');
    server.overrides.clear();
    list.answer(Response.json({ sites: [HOME, PARENTS] }));
    await pass(100);
    expect(screen.getAllByRole('link', { name: /別荘/ }).length).toBeGreaterThan(0);
  });

  it('finds a wrong name before the server does', async () => {
    const { user } = await open();
    await user.type(field('住まいの名前'), '　 {Enter}');
    expect(alerts()).toMatch(/1～50 文字/);
    expect(field('住まいの名前').getAttribute('aria-invalid')).toBe('true');
    expect(document.activeElement).toBe(field('住まいの名前'));
    await user.clear(field('住まいの名前'));
    await user.type(field('住まいの名前'), `${'𠮷'.repeat(51)}{Enter}`);
    expect(alerts()).toMatch(/1～50 文字/);
    expect(server.changes).toEqual([]);
    // Counted as the server does it.
    await user.clear(field('住まいの名前'));
    await user.type(field('住まいの名前'), `${'𠮷'.repeat(50)}{Enter}`);
    await heading(`${'𠮷'.repeat(50)}の準備`);
  });

  it('says what the server refuses, and adds only once', async () => {
    const { user } = await open();
    await user.type(field('住まいの名前'), '自宅{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/同じ名前の住まい/));
    await waitFor(() => expect(document.activeElement).toBe(field('住まいの名前')));

    const answer = later();
    server.overrides.set(ADD, answer.wait);
    await user.click(button('追加して次へ'));
    await waitFor(() => expect(button('追加しています…').disabled).toBe(true));
    await user.type(field('住まいの名前'), '{Enter}');
    expect(server.count(ADD)).toBe(2);
    answer.answer(failure(409, 'too_many_sites'));
    await waitFor(() => expect(alerts()).toMatch(/10 か所まで/));
    expect(field('住まいの名前').getAttribute('aria-invalid')).toBe('false');
    expect(field('住まいの名前').value).toBe('自宅');
  });

  it('takes a second click for the same one', async () => {
    await open();
    const input = field('住まいの名前');
    fireEvent.change(input, { target: { value: '別荘' } });
    // Before the button can be disabled.
    act(() => {
      input.form?.requestSubmit();
      input.form?.requestSubmit();
    });
    await heading('別荘の準備');
    expect(server.count(ADD)).toBe(1);
  });

  it('looks at the list again if it is not known whether it has worked', async () => {
    const { user } = await open();
    const lists = server.count(SITES);
    server.overrides.set(ADD, () => failure(503, 'unavailable'));
    await user.type(field('住まいの名前'), '別荘{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/追加できたか確認できませんでした/));
    await waitFor(() => expect(server.count(SITES)).toBe(lists + 1));
  });

  it('leads on if it has worked although the answer was lost', async () => {
    const { user } = await open();
    const lose = () => {
      server.users.alice = {
        password: '',
        sites: [HOME, PARENTS, { ...HOME, id: 12, name: '別荘' }],
      };
      return failure(503, 'unavailable');
    };
    const list = later();
    server.overrides.set(ADD, lose);
    server.overrides.set(SITES, list.wait);
    await user.type(field('住まいの名前'), ' 別荘{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/追加できたか確認できませんでした/));
    // Again, before the list says more. A second home under another name could not be deleted.
    server.overrides.clear();
    await user.click(button('追加して次へ'));
    await waitFor(() => expect(alerts()).toMatch(/同じ名前の住まい/));
    list.answer(Response.json({ sites: server.users.alice?.sites }));
    await waitFor(() => expect(alerts()).toMatch(/「別荘」は、先ほどの操作で追加されています/));
    await user.click(main().getByRole('link', { name: '「別荘」の準備に進む' }));
    await heading('別荘の準備');
  });

  it('takes no home for the lost one that is only shared', async () => {
    const { user } = await open();
    server.overrides.set(ADD, () => {
      server.users.alice = { password: '', sites: [HOME, { ...PARENTS, name: '別荘' }] };
      return failure(503, 'unavailable');
    });
    await user.type(field('住まいの名前'), '別荘{Enter}');
    // The list is there with the other home.
    await waitFor(() =>
      expect(screen.getAllByRole('link', { name: /別荘/ }).length).toBeGreaterThan(0),
    );
    expect(alerts()).toMatch(/追加できたか確認できませんでした/);
    expect(main().queryByRole('link', { name: /準備に進む/ })).toBeNull();
  });

  it('takes no home for the lost one that was there before', async () => {
    const { user } = await open();
    server.overrides.set(ADD, () => failure(503, 'unavailable'));
    await user.type(field('住まいの名前'), '別荘{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/追加できたか確認できませんでした/));
    server.overrides.clear();
    await user.clear(field('住まいの名前'));
    await user.type(field('住まいの名前'), '自宅{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/同じ名前の住まい/));
    expect(main().queryByRole('link', { name: /準備に進む/ })).toBeNull();
  });
});

describe('the steps of the installation', () => {
  const open = async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const app = openApp('/sites/1/settings/setup');
    await heading('自宅の準備');
    return app;
  };
  const current = () => main().getByRole('listitem', { current: 'step' }).textContent;
  const status = () =>
    main()
      .getAllByRole('status')
      .map((status) => status.textContent)
      .join('');

  it('go on by themselves up to the first reading', async () => {
    const { user, path } = await open();
    expect(current()).toContain('認証情報を発行する');
    await user.click(button('認証情報を発行'));
    await waitFor(() => expect(current()).toContain('コレクターを動かす'));
    expect(server.changes).toEqual([{ name: ISSUE, body: { name: 'コレクター' } }]);
    expect(text()).toContain('nck_made-up-20');
    expect(text()).toContain("--server-url 'https://battery.example'");
    expect(text()).not.toContain('--allow-insecure-server');
    expect(status()).toContain('待っています');
    const collector = { ...ONLINE, id: 20 };

    set({ credentials: [{ ...collector, device: 'unknown' }] });
    await pass(2000);
    expect(current()).toContain('蓄電システムを見つける');
    set({ credentials: [collector], device: DEVICE });
    await pass(2000);
    expect(current()).toContain('最初の測定値を受け取る');
    // It can still be saved, until the user leaves.
    expect(text()).toContain('nck_made-up-20');
    set({ credentials: [collector], device: READ, has_reading: true });
    await pass(2000);
    expect(status()).toContain('準備は完了です');
    expect(text()).toContain('nck_made-up-20');
    await user.click(main().getByRole('link', { name: /「現在」/ }));
    await heading('自宅');
    expect(path()).toBe('/sites/1');
  });

  it('lead to the values at once only if they were done before', async () => {
    set({ credentials: [ONLINE] });
    const { path, go } = await open();
    set({ credentials: [ONLINE], device: READ, had_device: true, has_reading: true });
    await pass(2000);
    // The device is still to be compared.
    expect(status()).toContain('準備は完了です');
    expect(text()).toContain('MADE-UP-0001');
    act(() => void go('/account'));
    await heading('アカウント');
    act(() => void go('/sites/1/settings/setup'));
    await heading('自宅');
    expect(path()).toBe('/sites/1');
  });

  it('are taken up again without the credential, which can be replaced', async () => {
    const used = credentialOf({ id: 8, last_seen_at: '2026-12-01T00:00:00Z' });
    set({ credentials: [credentialOf({ id: 7 }), used] });
    const { user } = await open();
    expect(current()).toContain('コレクターを動かす');
    expect(text()).toContain('発行したときに表示された認証情報');
    expect(text()).not.toContain('nck_');
    await user.click(button('認証情報を発行し直す'));
    await waitFor(() => expect(text()).toContain('nck_made-up-22'));
    // The one that nobody has used goes, but not the one of a collector.
    await waitFor(() => expect(server.changes).toHaveLength(2));
    expect(server.changes[1]?.name).toBe('DELETE /api/v1/sites/1/collectors/7');
    expect(main().queryByRole('button', { name: /発行し直す/ })).toBeNull();
  });

  it('keep the command within reach, also after a reload', async () => {
    set({ credentials: [{ ...ONLINE, device: 'not_found' }] });
    const { user } = await open();
    expect(current()).toContain('蓄電システムを見つける');
    expect(text()).toContain("--server-url 'https://battery.example'");
    await user.click(main().getByText('手順をもう一度見る'));
    await user.click(button('認証情報を発行し直す'));
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    // The one in use still works.
    expect(server.changes).toHaveLength(1);
  });

  it('drop a credential that was revoked elsewhere', async () => {
    const { user } = await open();
    const old = later();
    server.overrides.set(SETTINGS, old.wait);
    await pass(2000);
    await user.click(button('認証情報を発行'));
    await waitFor(() => expect(text()).toContain('nck_made-up-20'));
    // This answer is older than the credential, and does not know it.
    server.overrides.clear();
    old.answer(Response.json(settingsOf()));
    await pass(500);
    expect(text()).toContain('nck_made-up-20');
    await pass(4000);
    expect(text()).toContain('nck_made-up-20');

    set({ credentials: [credentialOf({ id: 33 })] });
    await pass(2000);
    expect(text()).not.toContain('nck_');
    expect(status()).toContain('先ほど発行した認証情報は失効しました');
    await user.click(button('認証情報を発行し直す'));
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    expect(status()).not.toContain('失効しました');
  });

  it('do not take an older answer for a revocation', async () => {
    const unused = credentialOf({ id: 7 });
    set({ credentials: [unused] });
    const { user } = await open();
    const [settings, revoked] = [later(), later()];
    server.overrides.set(SETTINGS, settings.wait);
    server.overrides.set('DELETE /api/v1/sites/1/collectors/7', revoked.wait);
    await pass(2000);
    await user.click(button('認証情報を発行し直す'));
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    // The one before is still being revoked.
    settings.answer(Response.json(settingsOf({ credentials: [unused] })));
    await pass(100);
    expect(text()).toContain('nck_made-up-21');
    server.overrides.clear();
    revoked.answer(new Response(null, { status: 204 }));
    await pass(100);
    expect(text()).toContain('nck_made-up-21');
  });

  it('never show the credential of one home under another', async () => {
    server.users.alice = { password: '', sites: [HOME, { ...PARENTS, role: 'owner' }] };
    const { user, go } = await open();
    // The other one has been open before, so it is shown without waiting for the server.
    act(() => void go('/sites/2/settings/setup'));
    await heading('実家の準備');
    act(() => void go('/sites/1/settings/setup'));
    await heading('自宅の準備');
    await user.click(button('認証情報を発行'));
    await waitFor(() => expect(text()).toContain('nck_made-up-20'));
    act(() => void go('/sites/2/settings/setup'));
    await heading('実家の準備');
    expect(document.body.textContent).not.toContain('nck_');
  });

  it('offer the device that was found instead of a former one', async () => {
    set({ credentials: [{ ...ONLINE, device: 'other_device_found' }], other_device: OTHER });
    const { user } = await open();
    expect(current()).toContain('MADE-UP-0002');
    expect(status()).toContain('ご自分の機器であれば');
    await user.click(button('この機器を登録する…'));
    const question = within(screen.getByRole('dialog', { name: 'この機器を登録しますか' }));
    // There is none that would lose its place.
    expect(question.queryByText(/元の機器は/)).toBeNull();
    await user.click(question.getByRole('button', { name: 'この機器を登録する' }));
    await waitFor(() => expect(document.activeElement?.textContent).toMatch(/登録しました/));
    expect(server.changes[0]?.body).toEqual({ key: 'a1', replaces: null });
  });

  it('ask whether the device is the right one, and lead back if not', async () => {
    const wrong = { credentials: [ONLINE], device: DEVICE, had_device: true };
    set(wrong);
    const { user, path } = await open();
    expect(current()).toContain('最初の測定値を受け取る');
    expect(current()).toContain('ご自分の機器ですか');
    expect(current()).toContain('MADE-UP-0001');
    // The first reading may be faster than the user.
    set({ ...wrong, device: READ, has_reading: true });
    await user.click(button('違う機器なので外す…'));
    const question = within(screen.getByRole('dialog', { name: '蓄電システムを外しますか' }));
    await user.click(question.getByRole('button', { name: 'この機器を外す' }));
    await waitFor(() => expect(document.activeElement?.textContent).toMatch(/外しました/));
    expect(server.changes.map(({ name }) => name)).toEqual(['DELETE /api/v1/sites/1/devices/5']);
    expect(path()).toBe('/sites/1/settings/setup');
    expect(current()).toContain('蓄電システムを見つける');

    const waiting = { ...ONLINE, device: 'other_device_found' } as const;
    const found = { credentials: [waiting], had_device: true, has_reading: true };
    set({ ...found, other_device: { ...OTHER, was_registered: true } });
    await pass(2000);
    expect(status()).toContain('以前登録していた機器だけです');
    expect(current()).toContain('コレクターが古い可能性があります');
    set({ ...found, other_device: OTHER });
    await pass(2000);
    expect(status()).toContain('ご自分の機器であれば');
    expect(current()).not.toContain('コレクターが古い');
  });

  it('still show the device when the first reading has come', async () => {
    const { user } = await open();
    await user.click(button('認証情報を発行'));
    await waitFor(() => expect(text()).toContain('nck_made-up-20'));
    const credentials = [{ ...ONLINE, id: 20 }];
    set({ credentials, device: READ, had_device: true, has_reading: true });
    await pass(2000);
    expect(status()).toContain('準備は完了です');
    expect(text()).toContain('ご自分の機器ですか');
    expect(button('違う機器なので外す…')).toBeDefined();
  });

  it('say how to choose from several devices', async () => {
    set({ credentials: [{ ...ONLINE, device: 'several_devices_found' }] });
    await open();
    expect(status()).toContain('蓄電システムが複数見つかりました');
    expect(status()).not.toContain('見つかりません');
    expect(current()).toContain('install --device-ip');
  });

  it('forget the credential with the screen', async () => {
    const { user, entry, go } = await open();
    await user.click(button('認証情報を発行'));
    await waitFor(() => expect(text()).toContain('nck_made-up-20'));
    expect(entry()).not.toContain('nck_');
    act(() => void go('/account'));
    await heading('アカウント');
    act(() => void go('/sites/1/settings/setup'));
    await heading('自宅の準備');
    expect(document.body.textContent).not.toContain('nck_');
    expect(JSON.stringify(localStorage) + JSON.stringify(sessionStorage)).not.toContain('nck_');
  });

  it('say why it does not go on', async () => {
    set({ credentials: [credentialOf()] });
    await open();
    for (const [settings, expected] of [
      [{ refused_connection: { reason: 'token_revoked', at: '' } }, /失効した認証情報/],
      [
        { refused_connection: { reason: 'collector_too_old', at: '' } },
        /コレクターのバージョンが古すぎます/,
      ],
      [
        { refused_connection: { reason: 'collector_too_new', at: '' } },
        /サーバーのバージョンが古すぎます/,
      ],
      [{ refused_connection: { reason: 'clock_skew', at: '' } }, /時計がずれています/],
      [{ refused_device: 'other_site' }, /別の住まいに登録されています/],
      [{ refused_device: 'other_device' }, /^別の蓄電システム/],
      [{ credentials: [{ ...ONLINE, device: 'not_found' }] }, /見つかりません/],
    ] as [Partial<SiteSettings>, RegExp][]) {
      set({ credentials: [credentialOf()], ...settings });
      await pass(2000);
      expect(status()).toMatch(expected);
      expect(current()).toContain('確認が必要');
    }
    set({ credentials: [ONLINE] });
    await pass(2000);
    expect(current()).toContain('進行中');
  });

  it('tell a failure, and go on after it', async () => {
    const { user } = await open();
    server.overrides.set(ISSUE, () => failure(409, 'too_many_collectors'));
    await user.click(button('認証情報を発行'));
    await waitFor(() => expect(alerts()).toMatch(/10 件まで/));
    server.overrides.set(SETTINGS, () => failure(503, 'unavailable'));
    await pass(20_000);
    expect(status()).toMatch(/最新の状態を確認できません/);
    expect(current()).toContain('認証情報を発行する');
    server.overrides.clear();
    await pass(2000);
    expect(status()).not.toMatch(/確認できません/);
  });
});

describe('the notices of a home', () => {
  const show = async (id: number, collector: object) => {
    openApp(`/sites/${id}`);
    await heading(id === 1 ? '自宅' : '実家');
    await waitFor(() => expect(FakeEventSource.open).toHaveLength(1));
    act(() =>
      FakeEventSource.last.send('state', {
        ...STATE,
        collector: { ...STATE.collector, ...collector },
      }),
    );
  };
  const none = { connection: 'offline', last_seen_at: null, device: 'unknown' };

  it.each([
    ['手順を見る', '/sites/1/settings/setup', none],
    ['「蓄電システム」を開く', '/sites/1/settings/device', { device: 'other_device_found' }],
    ['「蓄電システム」を開く', '/sites/1/settings/device', { device: 'several_devices_found' }],
    ['「コレクター」を開く', '/sites/1/settings/collector', { connection: 'offline' }],
  ])('lead the owner on: %s', async (name, address, collector) => {
    await show(1, collector);
    expect((await main().findByRole('link', { name })).getAttribute('href')).toBe(address);
  });

  it.each([
    [/所有者が準備を終えると/, none],
    [/所有者が設定で切り替える/, { device: 'other_device_found' }],
    [/所有者が選ぶ/, { device: 'several_devices_found' }],
    [/コレクターと通信できません/, { connection: 'offline' }],
  ])('offer viewers nothing that they cannot use: %s', async (text, collector) => {
    await show(2, collector);
    await main().findByText(text);
    expect(main().queryByRole('link')).toBeNull();
  });
});

describe('copying', () => {
  const open = async () => {
    set({ credentials: [credentialOf()] });
    const app = openApp('/sites/1/settings/setup');
    await heading('自宅の準備');
    return app;
  };

  it('takes the command as it is shown', async () => {
    const { user } = await open();
    await user.click(button('コマンドをコピー'));
    await main().findByText('コピーしました。');
    const command = await navigator.clipboard.readText();
    expect(command).toMatch(/^curl .*'https:\/\/battery\.example'$/);
    expect(text()).toContain(command);
  });

  it('selects the text if the browser does not allow more', async () => {
    const { user } = await open();
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('not allowed'));
    await user.click(button('コマンドをコピー'));
    await main().findByText(/選択しました/);
    expect(window.getSelection()?.toString()).toMatch(/^curl .*'https:\/\/battery\.example'$/);
  });
});

describe('the settings', () => {
  const TITLES = { name: '住まいの名前', device: '蓄電システム', collector: 'コレクター' };
  const open = async (section?: keyof typeof TITLES, settings: Partial<SiteSettings> = {}) => {
    set({ credentials: [ONLINE], device: DEVICE, has_reading: true, ...settings });
    const app = openApp(`/sites/1/settings${section ? `/${section}` : ''}`);
    await heading(section ? TITLES[section] : '自宅の設定');
    return app;
  };
  const row = (name: string) =>
    main().getByRole('link', { name: new RegExp(`^${name}`) }).textContent;
  const dialog = (name: string | RegExp) => within(screen.getByRole('dialog', { name }));

  it('are only offered to the owner', async () => {
    const { user, path } = await open();
    expect(screen.getAllByRole('link', { name: '設定', current: 'page' })).toHaveLength(2);
    // The other home is shared, and has no such screen.
    await user.click(screen.getAllByRole('link', { name: /実家/ })[0] as HTMLElement);
    await heading('実家');
    expect(path()).toBe('/sites/2');
    expect(screen.queryByRole('link', { name: '設定' })).toBeNull();
  });

  it('stay open when an owner goes to another home of theirs', async () => {
    server.users.alice = { password: '', sites: [HOME, { ...PARENTS, role: 'owner' }] };
    const { user } = await open();
    await user.click(screen.getAllByRole('link', { name: /実家/ })[0] as HTMLElement);
    await heading('実家の設定');
  });

  it.each([
    '/sites/2/settings',
    '/sites/2/settings/setup',
    '/sites/2/settings/device',
    '/sites/2/settings/collector',
    '/sites/2/settings/sharing',
  ])('refuse viewers: %s', async (path) => {
    const { user } = openApp(path);
    await heading('この画面を使えるのは所有者だけです');
    await user.click(screen.getByRole('link', { name: '「現在」を開く' }));
    await heading('実家');
  });

  it.each(['/sites/9/settings', '/sites/x/settings', '/sites/01/settings/setup'])(
    'do not say whether there is a home: %s',
    async (path) => {
      openApp(path);
      await heading('住まいが見つかりません');
    },
  );

  it('name the time zone of a home that is elsewhere', async () => {
    server.users.alice = { password: '', sites: [{ ...HOME, timezone: 'Europe/Paris' }] };
    await open();
    expect(text()).toContain('Europe/Paris');
    expect(text()).not.toContain('日本');
  });

  it('show what is set, and keep it up to date', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    server.viewers = [{ id: 2, username: 'bob', since: '2026-12-20T00:00:00Z' }];
    await open();
    await waitFor(() => expect(row('共有')).toMatch(/^共有 1\s人$/));
    expect(row('住まいの名前')).toBe('住まいの名前 自宅');
    expect(row('蓄電システム')).toBe('蓄電システム 通信中');
    expect(row('コレクター')).toBe('コレクター 接続中');
    const fact = () =>
      main()
        .getByText(/^タイムゾーン/)
        .closest('li')?.textContent;
    expect(fact()).toMatch(/変更できません 日本$/);
    // It is for the detail alone.
    expect(text()).not.toContain('MADE-UP-0001');
    expect(text()).not.toContain('準備の手順');
    server.viewers = [];
    server.invitations = [invitationOf()];
    set({ credentials: [credentialOf()] });
    await pass(15_000);
    expect(row('共有')).toMatch(/^共有 なし（招待中 1\s件）$/);
    expect(row('蓄電システム')).toBe('蓄電システム 未登録');
    expect(row('コレクター')).toBe('コレクター 未使用');
    expect(main().getByRole('link', { name: '準備の手順を続ける' }).getAttribute('href')).toBe(
      '/sites/1/settings/setup',
    );
    set({ credentials: [], has_reading: true });
    server.overrides.set('GET /api/v1/sites/1/members', () => failure(503, 'unavailable'));
    await pass(5000);
    expect(row('コレクター')).toBe('コレクター 認証情報なし');
    // What was there last is not wrong for that.
    expect(row('共有')).toMatch(/^共有 なし（招待中 1\s件）$/);
  });

  it.each([
    [[{ connection: 'offline' }, { connection: 'online' }], '接続中'],
    [[{ connection: 'offline' }, { connection: 'connecting' }], '接続待ち'],
    [[{ connection: 'offline' }, { last_seen_at: null }], '未接続'],
  ] as const)('sum up several collectors: %j', async (connections, expected) => {
    await open(undefined, {
      credentials: connections.map((one, id) => ({ ...ONLINE, id: id + 1, ...one })),
    });
    expect(row('コレクター')).toBe(`コレクター ${expected}`);
  });

  it('lead to the details and back, without a detour in the history', async () => {
    const { user, path, entry, back } = await open();
    const before = entry();
    for (const [name, title, address] of [
      ['住まいの名前', '住まいの名前', 'name'],
      ['蓄電システム', '蓄電システム', 'device'],
      ['コレクター', 'コレクター', 'collector'],
      ['共有', '共有', 'sharing'],
    ] as const) {
      const link = () => main().getByRole('link', { name: new RegExp(`^${name}`) });
      await user.click(link());
      const opened = await heading(title);
      expect(path()).toBe(`/sites/1/settings/${address}`);
      expect(document.title).toBe(`${title}（自宅） - Nichikon`);
      expect(document.activeElement).toBe(opened);
      // Still the same screen for the menu.
      expect(screen.getAllByRole('link', { name: '設定', current: 'page' })).toHaveLength(2);
      await user.click(main().getByRole('link', { name: '自宅の設定' }));
      await heading('自宅の設定');
      expect(entry()).toBe(before);
      expect(document.activeElement).toBe(link());
    }
    // The button of the browser does the same.
    await user.click(main().getByRole('link', { name: /^共有/ }));
    await heading('共有');
    act(() => void back());
    await heading('自宅の設定');
    expect(document.activeElement).toBe(main().getByRole('link', { name: /^共有/ }));
  });

  it('have the focus on their title after the way back from the steps', async () => {
    const { user, back } = await open(undefined, { has_reading: false, device: null });
    const title = () => screen.getByRole('heading', { level: 1 });
    // Whatever the browser has opened itself is left as it is.
    expect(document.activeElement).toBe(document.body);
    await user.click(main().getByRole('link', { name: '準備の手順を続ける' }));
    await heading('自宅の準備');
    expect(document.activeElement).toBe(title());
    act(() => void back());
    await heading('自宅の設定');
    expect(document.activeElement).toBe(title());
  });

  it('are above a detail that was opened with its address', async () => {
    const { user, path } = await open('device');
    await user.click(main().getByRole('link', { name: '自宅の設定' }));
    await heading('自宅の設定');
    expect(path()).toBe('/sites/1/settings');
  });

  it('have no other parts', async () => {
    set({});
    openApp('/sites/1/settings/other');
    await heading('ページが見つかりません');
  });

  it('show the device, and when anything was last heard', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: Date.parse('2026-12-24T03:00:00Z') });
    await open('device');
    for (const expected of ['通信中', 'MADE-UP-0001', '2026年12月1日', '最後の通信9:00']) {
      expect(text()).toContain(expected);
    }
    set({ credentials: [credentialOf()], device: { ...DEVICE, serial_number: null } });
    await pass(5000);
    expect(text()).toContain('製造番号不明');
    expect(text()).toContain('不明（コレクターが未接続）');
  });

  it('show the credentials, and when they were last used', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: Date.parse('2026-12-24T03:00:00Z') });
    await open('collector');
    for (const expected of ['接続中', '最後の接続9:00', '0.1.0']) {
      expect(text()).toContain(expected);
    }
    set({ credentials: [credentialOf()], device: DEVICE });
    await pass(5000);
    expect(text()).toContain('未使用');
  });

  it('change the name everywhere', async () => {
    const { user } = await open('name');
    const input = field('名前');
    expect(input.value).toBe('自宅');
    await user.clear(input);
    await user.type(input, '新居{Enter}');
    await main().findByRole('link', { name: '新居の設定' });
    expect(server.changes).toEqual([{ name: 'PATCH /api/v1/sites/1', body: { name: '新居' } }]);
    const done = main().getByText('名前を「新居」に変更しました。');
    await waitFor(() => expect(document.activeElement).toBe(done));
    expect(screen.queryAllByRole('link', { name: /自宅/ })).toEqual([]);
    expect(field('名前').value).toBe('新居');
  });

  it('get a name that was changed elsewhere before long', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await open('name');
    server.users.alice = { password: '', sites: [{ ...HOME, name: '新居' }, PARENTS] };
    await pass(60_000);
    expect(screen.getAllByRole('link', { name: /新居/ }).length).toBeGreaterThan(0);
    await main().findByRole('link', { name: '新居の設定' });
    expect(field('名前').value).toBe('新居');
  });

  it('issue a credential that is shown once', async () => {
    const { user } = await open('collector');
    await user.type(field('新しい認証情報の名前'), 'NAS{Enter}');
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    expect(server.changes).toEqual([{ name: ISSUE, body: { name: 'NAS' } }]);
    expect(field('新しい認証情報の名前').value).toBe('');
    await waitFor(() => expect(main().getByRole('heading', { name: /NAS/ })).toBeDefined());
    await waitFor(() => expect(document.activeElement?.textContent).toMatch(/発行しました/));
    // What has to be done now follows at once.
    expect(document.activeElement?.nextElementSibling?.textContent).toContain('nck_made-up-21');

    await user.click(button('認証情報をコピー'));
    await main().findByText('コピーしました。');
    await user.type(field('新しい認証情報の名前'), 'PC{Enter}');
    await waitFor(() => expect(text()).toContain('nck_made-up-22'));
    expect(text()).not.toContain('nck_made-up-21');
    // That was the last one.
    expect(text()).not.toContain('コピーしました。');
  });

  it('offer no way out as long as the credential is shown', async () => {
    const { user, path } = await open('collector', { has_reading: false });
    await user.type(field('新しい認証情報の名前'), 'NAS{Enter}');
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    expect(main().queryByRole('link', { name: '準備の手順を続ける' })).toBeNull();
    // Only the way back, and what is behind it says nothing any more.
    expect(main().getAllByRole('link')).toHaveLength(1);
    await user.click(main().getByRole('link', { name: '自宅の設定' }));
    await heading('自宅の設定');
    expect(path()).toBe('/sites/1/settings');
    await user.click(main().getByRole('link', { name: /^コレクター/ }));
    await heading('コレクター');
    expect(text()).not.toContain('nck_');
    expect(text()).not.toContain('発行しました');
  });

  it('drop a credential that has been revoked', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user } = await open('collector');
    await user.type(field('新しい認証情報の名前'), 'NAS{Enter}');
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    await pass(5000);
    expect(text()).toContain('nck_made-up-21');
    set({ credentials: [ONLINE], device: DEVICE, has_reading: true });
    await pass(5000);
    expect(text()).not.toContain('nck_');
    expect(text()).toContain('先ほど発行した認証情報は失効しました');
    // Nobody can be asked to use it any more.
    expect(text()).not.toContain('認証情報を発行しました');
    await user.type(field('新しい認証情報の名前'), 'PC{Enter}');
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    expect(text()).toContain('認証情報を発行しました');
  });

  it('always have the steps that start a collector', async () => {
    const { user } = await open('collector');
    await user.click(main().getByText('コレクターを動かす手順'));
    expect(text()).toContain("--server-url 'https://battery.example'");
    expect(text()).toContain('発行したときに表示された認証情報');
    // What is on the screen of the computer is all that has to be looked for.
    expect(main().getByText('うまくいかないとき').closest('details')?.open).toBe(false);
    for (const [said, help] of [
      ['the server refused the credential', '認証情報が違うか'],
      ['another program on this computer uses the UDP port', '別のソフト'],
      ['no connection so far', 'https://battery.example\u00a0を開けることと'],
    ] as const) {
      expect(main().getByText(said).nextElementSibling?.textContent).toContain(help);
    }
  });

  it('show the commands of the chosen system, also at the next step', async () => {
    const { user, go } = await open('collector');
    await user.click(main().getByText('コレクターを動かす手順'));
    expect(text()).toContain('sudo /usr/local/bin/nichikon-collector uninstall');
    expect(text()).toContain('this computer does not use systemd');
    expect(text()).toContain('貼り付けるには Ctrl+Shift+V を押します');
    expect(text()).not.toContain('FileVault');
    await user.click(button('macOS'));
    expect(text()).toContain("Nichikon Collector/nichikon-collector' uninstall");
    expect(text()).toContain('貼り付けるには command+V を押します');
    expect(text()).toContain('FileVault');
    await user.click(button('Windows'));
    expect(button('Windows').getAttribute('aria-pressed')).toBe('true');
    expect(text()).toContain("install.ps1))) --server-url 'https://battery.example'");
    expect(text()).toContain('nichikon-collector.exe" uninstall');
    expect(text()).not.toContain('sudo');
    expect(text()).not.toContain('systemd');

    set({ credentials: [{ ...ONLINE, device: 'several_devices_found' }] });
    act(() => void go('/sites/1/settings/setup'));
    await waitFor(() => expect(text()).toContain('nichikon-collector.exe" install --device-ip'));
    await user.click(main().getAllByRole('button', { name: 'Linux' })[0] as HTMLElement);
  });

  it('point to the field that is wrong', async () => {
    const { user } = await open('name');
    expect(field('名前').getAttribute('aria-invalid')).toBe('false');
    await user.clear(field('名前'));
    await user.click(button('名前を変更'));
    expect(field('名前').getAttribute('aria-invalid')).toBe('true');
    expect(document.activeElement).toBe(field('名前'));
  });

  it('show the last of all contacts', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: Date.parse('2026-12-24T03:00:00Z') });
    const at = (id: number, hour: number) =>
      credentialOf({ id, last_seen_at: `2026-12-24T0${hour}:00:00Z` });
    await open('device', { credentials: [at(1, 1), at(2, 2), credentialOf({ id: 3 }), at(4, 0)] });
    expect(text()).toContain('最後の通信11:00');
  });

  it('revoke a credential only after a question', async () => {
    const { user } = await open('collector');
    await user.click(button('「Raspberry Pi」（番号 1）を失効させる'));
    const question = dialog(/失効させますか/);
    // Not the button that cannot be undone.
    expect(document.activeElement).toBe(question.getByRole('heading'));
    expect(question.getByText(/すぐに切断され/)).toBeDefined();
    await user.click(question.getByRole('button', { name: '閉じる' }));
    expect(server.changes).toEqual([]);

    await user.click(button('「Raspberry Pi」（番号 1）を失効させる'));
    server.overrides.set('DELETE /api/v1/sites/1/collectors/1', () => failure(503, 'unavailable'));
    const revoke = () => dialog(/失効させますか/).getByRole('button', { name: '失効させる' });
    await user.click(revoke());
    await waitFor(() =>
      expect(dialog(/失効させますか/).getByRole('alert').textContent).toMatch(/混み合って/),
    );
    server.overrides.clear();
    await user.click(revoke());
    await main().findByText('有効な認証情報はありません。');
    expect(screen.queryByRole('dialog')).toBeNull();
    await waitFor(() => expect(document.activeElement?.textContent).toMatch(/失効させました/));
    expect(server.changes).toEqual([{ name: 'DELETE /api/v1/sites/1/collectors/1', body: null }]);
  });

  it('say so if a credential has gone while the question was open', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user } = await open('collector');
    await user.click(button('「Raspberry Pi」（番号 1）を失効させる'));
    server.overrides.set('DELETE /api/v1/sites/1/collectors/1', () => {
      // Done, but the answer is lost.
      set({ device: DEVICE, has_reading: true });
      return failure(503, 'unavailable');
    });
    await user.click(dialog(/失効させますか/).getByRole('button', { name: '失効させる' }));
    await pass(5000);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement?.textContent).toMatch(/番号 1）はすでに失効しています/);
  });

  it('take over a new name everywhere if the answer was lost', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user } = await open('name');
    server.overrides.set('PATCH /api/v1/sites/1', () => {
      server.users.alice = { password: '', sites: [{ ...HOME, name: '新居' }, PARENTS] };
      return failure(503, 'unavailable');
    });
    await user.clear(field('名前'));
    await user.type(field('名前'), '新居{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/混み合って/));
    await pass(5000);
    await main().findByRole('link', { name: '新居の設定' });
    expect(screen.getAllByRole('link', { name: /新居/ }).length).toBeGreaterThan(0);
    expect(screen.queryAllByRole('link', { name: /自宅/ })).toEqual([]);
  });

  it('change to a new device after a question that names it', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const waiting = { ...ONLINE, device: 'other_device_found' } as const;
    const { user } = await open('device', { credentials: [waiting], other_device: OTHER });
    expect(text()).toContain('新しい蓄電システムが見つかりました');
    expect(text()).toContain('応答なし（別の機器が見つかりました）');
    const ask = () => user.click(button('この機器に切り替える…'));
    const question = () => dialog('この機器に切り替えますか');
    const agree = () =>
      user.click(question().getByRole('button', { name: 'この機器に切り替える' }));
    await ask();
    for (const expected of ['NEW-MODEL', 'MADE-UP-0002', 'MADE-UP-0001']) {
      expect(question().getByText(expected)).toBeDefined();
    }
    expect(question().getByText(/これまでの測定値はすべて残り/)).toBeDefined();
    expect(question().getByText(/元の機器は登録から外れ/)).toBeDefined();
    expect(question().getByText(/ここに表示されるのは一台だけです/)).toBeDefined();
    const path = 'POST /api/v1/sites/1/devices';
    server.overrides.set(path, () => failure(409, 'device_elsewhere'));
    await agree();
    await waitFor(() =>
      expect(question().getByRole('alert').textContent).toMatch(/別の住まいに登録されています/),
    );
    server.overrides.clear();

    // Another one has been found while the user was reading. It is a new question.
    const another = { ...OTHER, key: 'b2', serial_number: 'MADE-UP-0003' };
    set({ credentials: [waiting], device: DEVICE, has_reading: true, other_device: another });
    await pass(5000);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement?.textContent).toMatch(/機器の状態が変わりました/);
    await ask();
    await agree();
    await waitFor(() => expect(document.activeElement?.textContent).toMatch(/登録しました/));
    expect(server.changes).toEqual([{ name: path, body: { key: 'b2', replaces: 5 } }]);
    // The collector still has to change.
    await waitFor(() => expect(text()).toContain('新しい機器への切り替え待ち'));
    expect(text()).toContain('数分たっても切り替わらない場合');
    expect(text()).not.toContain('新しい蓄電システムが見つかりました');
    expect(main().queryByRole('button', { name: /切り替える/ })).toBeNull();
    set({ ...server.settings, credentials: [ONLINE] });
    await pass(5000);
    expect(text()).toContain('通信中');
    expect(text()).not.toContain('数分たっても切り替わらない場合');
  });

  it.each([
    ['by_hand', /手順は、見つかった機器の情報の下に/, /コレクターを更新すると/],
    ['device_in_use', /別のコレクターが読み取っています/, /MADE-UP-0002/],
    ['other_site', /別の住まいに登録されています/, /MADE-UP-0002/],
  ] as const)(
    'explain a device that cannot be taken at once: %s',
    async (registration, ...texts) => {
      await open('device', { other_device: { ...OTHER, registration } });
      for (const expected of texts) expect(text()).toMatch(expected);
      expect(main().queryByRole('button', { name: /切り替える/ })).toBeNull();
    },
  );

  it('help with a device that does not tell its serial number', async () => {
    const { user } = await open('device', { other_device: { ...OTHER, serial_number: null } });
    await user.click(button('この機器に切り替える…'));
    const question = dialog('この機器に切り替えますか');
    expect(question.getByText(/製造番号を読み取れませんでした/)).toBeDefined();
    expect(question.queryByText(/製造番号と比べて/)).toBeNull();
  });

  it('offer the way back to a former device', async () => {
    await open('device', {
      credentials: [{ ...ONLINE, device: 'other_device_found' }],
      other_device: { ...OTHER, was_registered: true },
    });
    expect(text()).toContain('以前登録していた蓄電システムが見つかりました');
    expect(text()).not.toContain('コレクターが古い');
    expect(button('この機器に切り替える…')).toBeDefined();
  });

  it('say how long it takes until a new device is found', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await open('device');
    const help = () => main().getByText('機器を交換したとき').closest('details')?.open;
    expect(help()).toBe(false);
    const missing = { ...ONLINE, device: 'not_found' } as const;
    set({ credentials: [missing], device: DEVICE, has_reading: true });
    await pass(5000);
    expect(help()).toBe(true);
    expect(text()).toContain(
      '見つかると、ここで切り替えられます。見つかるまで最長 1 時間ほどかかります。',
    );
    expect(text()).toContain('コレクターを再起動してください');
  });

  it('say what happens with the next device', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await open('device', { device: null });
    expect(text()).toContain('自動で登録されます');
    const several = { ...ONLINE, device: 'several_devices_found' } as const;
    set({ credentials: [several], had_device: true, has_reading: true });
    await pass(5000);
    expect(text()).toContain('確認して登録してください');
    expect(text()).not.toContain('自動で登録されます');
    expect(text()).toContain('install --device-ip');
  });

  it('do not ask about the next device what was asked about the last one', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user } = await open('device', { credentials: [credentialOf()] });
    await user.click(button('機器を外す…'));
    set({ credentials: [credentialOf()], device: { ...DEVICE, id: 6 }, has_reading: true });
    await pass(5000);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement?.textContent).toMatch(/機器の状態が変わりました/);
  });

  it('release the device after a question', async () => {
    const { user } = await open('device');
    await user.click(button('機器を外す…'));
    const question = () => dialog('蓄電システムを外しますか');
    const release = () =>
      question().getByRole<HTMLButtonElement>('button', { name: 'この機器を外す' });
    expect(question().getByText(/これまでの測定値はすべて残り/)).toBeDefined();
    // What matters most, before everything else.
    const first = question().getByRole('heading').nextElementSibling?.firstElementChild;
    expect(first?.textContent).toMatch(/^機器を交換した場合は、外す必要はありません/);

    const path = 'DELETE /api/v1/sites/1/devices/5';
    server.overrides.set(path, () => failure(503, 'unavailable'));
    await user.click(release());
    await waitFor(() => expect(question().getByRole('alert').textContent).toMatch(/混み合って/));
    server.overrides.clear();
    await user.click(release());
    await main().findByText(/まだ登録されていません/);
    expect(server.changes).toEqual([{ name: path, body: null }]);
    await waitFor(() => expect(document.activeElement?.textContent).toMatch(/外しました/));
  });

  it('warn of a collector that is refused, unless another one works', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: Date.parse('2026-12-24T03:00:00Z') });
    const refused_connection = { reason: 'clock_skew', at: '2026-12-24T02:30:00Z' } as const;
    await open('collector', { credentials: [credentialOf()], refused_connection });
    expect(text()).toContain('時計がずれています');
    expect(text()).toContain('11:30');
    set({ credentials: [ONLINE], refused_connection });
    await pass(5000);
    expect(text()).not.toContain('時計がずれています');
  });

  it('say on the first screen what is wrong, and where to do something about it', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: Date.parse('2026-12-24T03:00:00Z') });
    const refused_connection = { reason: 'clock_skew', at: '2026-12-24T02:30:00Z' } as const;
    const { user } = await open(undefined, { credentials: [credentialOf()], refused_connection });
    expect(text()).toMatch(/時計がずれています（11:30\s時点）/);
    await user.click(main().getByRole('link', { name: '「コレクター」を開く' }));
    await heading('コレクター');
    expect(text()).toContain('時刻を自動で合わせる');
    await user.click(main().getByRole('link', { name: '自宅の設定' }));
    await heading('自宅の設定');
    // The question about a device comes first, since only the owner can answer it.
    set({ credentials: [credentialOf()], refused_connection, other_device: OTHER });
    await pass(5000);
    expect(text()).toContain('蓄電システムが見つかりました');
    expect(text()).not.toContain('時計がずれています');
    await user.click(main().getByRole('link', { name: '「蓄電システム」を開く' }));
    await heading('蓄電システム');
    expect(text()).toContain('ご自分の機器であれば');
    set({ credentials: [ONLINE], device: DEVICE, has_reading: true, refused_connection });
    await pass(5000);
    act(() => void user.click(main().getByRole('link', { name: '自宅の設定' })));
    await heading('自宅の設定');
    expect(text()).not.toMatch(/時計|見つかりました/);
  });

  it('end with the session', async () => {
    const { user } = await open('collector');
    server.user = null;
    await user.type(field('新しい認証情報の名前'), 'NAS{Enter}');
    await heading('ログイン');
  });

  it('ask nothing while nobody is looking', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await open();
    act(() => setVisibility('hidden'));
    const count = server.requests.length;
    // Each query looks once whether it is still needed, 5 minutes after it was made.
    await pass(310_000);
    expect(server.requests).toHaveLength(count);
    expect(vi.getTimerCount()).toBe(0);
    act(() => setVisibility('visible'));
    await pass(5000);
    expect(server.count(SETTINGS)).toBeGreaterThan(1);
  });
});
