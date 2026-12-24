import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { SiteSettings } from '../api/client';
import { heading, openApp } from '../test/app';
import { FakeEventSource, STATE } from '../test/eventSource';
import { setVisibility } from '../test/page';
import { credentialOf, FakeServer, failure, HOME, later, PARENTS } from '../test/server';

const SITES = 'GET /api/v1/sites';
const ADD = 'POST /api/v1/sites';
const SETTINGS = 'GET /api/v1/sites/1/settings';
const ISSUE = 'POST /api/v1/sites/1/collectors';
const DEVICE = {
  id: 5,
  product_code: 'MADE-UP',
  serial_number: 'MADE-UP-0001',
  bound_at: '2026-12-01T00:00:00Z',
};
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
  const open = async () => {
    const app = openApp('/account/new-home');
    await heading('家を追加');
    return app;
  };

  it('is where somebody without a home is led', async () => {
    server.users.alice = { password: '', sites: [] };
    const { user, path } = openApp('/');
    await heading('表示できる家がありません');
    await user.click(screen.getByRole('link', { name: '家を追加' }));
    await heading('家を追加');
    expect(path()).toBe('/account/new-home');
  });

  it('is reached from the account', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    await user.click(main().getByRole('link', { name: '家を追加' }));
    await heading('家を追加');
  });

  it('leads to the steps, and the home is in the list at once', async () => {
    const { user, path, back } = await open();
    await user.type(field('家の名前'), ' 別荘　');
    const lists = server.count(SITES);
    await user.click(button('追加して次へ'));
    await heading('別荘の準備');
    expect(path()).toBe('/sites/12/settings/setup');
    expect(server.changes).toEqual([{ name: ADD, body: { name: '別荘', timezone: 'Asia/Tokyo' } }]);
    expect(server.count(SITES)).toBe(lists);
    expect(screen.getAllByRole('link', { name: /別荘/ }).length).toBeGreaterThan(0);
    // Not to a form that would add it once more.
    back();
    expect(path()).not.toBe('/account/new-home');
  });

  it('suggests the time zone of Japan and has others', async () => {
    const { user } = await open();
    const zone = screen.getByRole<HTMLSelectElement>('combobox', { name: /タイムゾーン/ });
    expect(zone.value).toBe('Asia/Tokyo');
    const names = [...zone.options].map((option) => option.value);
    expect(new Set(names).size).toBe(names.length);
    await user.selectOptions(zone, 'Europe/Paris');
    await user.type(field('家の名前'), 'Paris{Enter}');
    await heading('Parisの準備');
    expect(server.changes[0]?.body).toEqual({ name: 'Paris', timezone: 'Europe/Paris' });
  });

  it('finds a wrong name before the server does', async () => {
    const { user } = await open();
    await user.type(field('家の名前'), '　 {Enter}');
    expect(alerts()).toMatch(/1～50 文字/);
    expect(field('家の名前').getAttribute('aria-invalid')).toBe('true');
    expect(document.activeElement).toBe(field('家の名前'));
    await user.clear(field('家の名前'));
    await user.type(field('家の名前'), `${'𠮷'.repeat(51)}{Enter}`);
    expect(alerts()).toMatch(/1～50 文字/);
    expect(server.changes).toEqual([]);
    // Counted as the server does it.
    await user.clear(field('家の名前'));
    await user.type(field('家の名前'), `${'𠮷'.repeat(50)}{Enter}`);
    await heading(`${'𠮷'.repeat(50)}の準備`);
  });

  it('says what the server refuses, and adds only once', async () => {
    const { user } = await open();
    await user.type(field('家の名前'), '自宅{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/同じ名前の家/));
    expect(document.activeElement).toBe(field('家の名前'));

    const answer = later();
    server.overrides.set(ADD, answer.wait);
    await user.click(button('追加して次へ'));
    await waitFor(() => expect(button('追加しています…').disabled).toBe(true));
    await user.type(field('家の名前'), '{Enter}');
    expect(server.count(ADD)).toBe(2);
    answer.answer(failure(409, 'too_many_sites'));
    await waitFor(() => expect(alerts()).toMatch(/10 軒まで/));
    expect(field('家の名前').getAttribute('aria-invalid')).toBe('false');
    expect(field('家の名前').value).toBe('自宅');
  });

  it('takes a second click for the same one', async () => {
    await open();
    const input = field('家の名前');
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
    await user.type(field('家の名前'), '別荘{Enter}');
    await waitFor(() => expect(alerts()).toMatch(/追加できたかどうかは分かりません/));
    await waitFor(() => expect(server.count(SITES)).toBe(lists + 1));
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
    await waitFor(() => expect(current()).toContain('collector を動かす'));
    expect(server.changes).toEqual([{ name: ISSUE, body: { name: 'collector' } }]);
    expect(text()).toContain('nck_made-up-20');
    expect(text()).toContain("--server-url 'https://battery.example'");
    expect(text()).not.toContain('--allow-insecure-server');
    expect(status()).toContain('待っています');

    set({ credentials: [{ ...ONLINE, device: 'unknown' }] });
    await pass(2000);
    expect(current()).toContain('蓄電システムを見つける');
    set({ credentials: [ONLINE], device: DEVICE });
    await pass(2000);
    expect(current()).toContain('最初の測定値を受け取る');
    // It can still be saved, until the user leaves.
    expect(text()).toContain('nck_made-up-20');
    set({ credentials: [ONLINE], device: DEVICE, has_reading: true });
    await pass(2000);
    expect(status()).toContain('準備は終わりです');
    expect(text()).toContain('nck_made-up-20');
    await user.click(main().getByRole('link', { name: /「現在」/ }));
    await heading('自宅');
    expect(path()).toBe('/sites/1');
  });

  it('lead to the values at once if nothing is left to save', async () => {
    set({ credentials: [ONLINE] });
    const { path } = await open();
    set({ credentials: [ONLINE], has_reading: true });
    await pass(2000);
    await heading('自宅');
    expect(path()).toBe('/sites/1');
  });

  it('are taken up again without the credential, which can be replaced', async () => {
    const used = credentialOf({ id: 8, last_seen_at: '2026-12-01T00:00:00Z' });
    set({ credentials: [credentialOf({ id: 7 }), used] });
    const { user } = await open();
    expect(current()).toContain('collector を動かす');
    expect(text()).toContain('発行したときに控えた');
    expect(text()).not.toContain('nck_');
    await user.click(button('認証情報を発行し直す'));
    await waitFor(() => expect(text()).toContain('nck_made-up-22'));
    // The one that nobody has used goes, but not the one of a collector.
    await waitFor(() => expect(server.changes).toHaveLength(2));
    expect(server.changes[1]?.name).toBe('DELETE /api/v1/sites/1/collectors/7');
    expect(main().queryByRole('button', { name: /発行し直す/ })).toBeNull();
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
      [{ refused_connection: { reason: 'collector_too_old', at: '' } }, /collector が古すぎます/],
      [{ refused_connection: { reason: 'collector_too_new', at: '' } }, /サーバーが古すぎます/],
      [{ refused_connection: { reason: 'clock_skew', at: '' } }, /時計がずれています/],
      [{ refused_device: 'other_site' }, /別の家に登録されています/],
      [{ refused_device: 'other_device' }, /登録とは別の蓄電システム/],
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
    ['設定を開く', '/sites/1/settings', { device: 'other_device_found' }],
  ])('lead the owner on: %s', async (name, address, collector) => {
    await show(1, collector);
    expect((await main().findByRole('link', { name })).getAttribute('href')).toBe(address);
  });

  it('offer viewers nothing that they cannot use', async () => {
    await show(2, none);
    await main().findByText(/家の所有者が収集機器を動かすと/);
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
    expect(command).toMatch(/^\(printf .*\)$/);
    expect(text()).toContain(command);
  });

  it('selects the text if the browser does not allow more', async () => {
    const { user } = await open();
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('not allowed'));
    await user.click(button('コマンドをコピー'));
    await main().findByText(/選択しました/);
    expect(window.getSelection()?.toString()).toMatch(/^\(printf .*\)$/);
  });
});

describe('the settings', () => {
  const open = async (settings: Partial<SiteSettings> = {}) => {
    set({ credentials: [ONLINE], device: DEVICE, has_reading: true, ...settings });
    const app = openApp('/sites/1/settings');
    await heading('自宅の設定');
    return app;
  };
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

  it.each(['/sites/2/settings', '/sites/2/settings/setup'])('refuse viewers: %s', async (path) => {
    const { user } = openApp(path);
    await heading('この画面は家の所有者だけが使えます');
    await user.click(screen.getByRole('link', { name: '「現在」を開く' }));
    await heading('実家');
  });

  it.each(['/sites/9/settings', '/sites/x/settings', '/sites/01/settings/setup'])(
    'do not say whether there is a home: %s',
    async (path) => {
      openApp(path);
      await heading('家が見つかりません');
    },
  );

  it('show the device, and when anything was last heard', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: Date.parse('2026-12-24T03:00:00Z') });
    await open();
    for (const expected of [
      '応答しています',
      'MADE-UP-0001',
      '2026年12月1日',
      '最後の通信9:00',
      '最後の接続9:00',
      '接続中',
      '0.1.0',
      'Asia/Tokyo',
    ]) {
      expect(text()).toContain(expected);
    }
    expect(text()).not.toContain('準備の手順');
    set({ credentials: [credentialOf()], device: { ...DEVICE, serial_number: null } });
    await pass(5000);
    expect(text()).toContain('製造番号不明');
    expect(text()).toContain('まだ使われていません');
    expect(text()).toContain('不明（collector がつながっていません）');
    expect(main().getByRole('link', { name: '準備の手順を続ける' }).getAttribute('href')).toBe(
      '/sites/1/settings/setup',
    );
  });

  it('change the name everywhere', async () => {
    const { user } = await open();
    const input = field('家の名前');
    expect(input.value).toBe('自宅');
    await user.clear(input);
    await user.type(input, '新居{Enter}');
    await heading('新居の設定');
    expect(server.changes).toEqual([{ name: 'PATCH /api/v1/sites/1', body: { name: '新居' } }]);
    const done = main().getByText('名前を「新居」に変更しました。');
    await waitFor(() => expect(document.activeElement).toBe(done));
    expect(screen.queryAllByRole('link', { name: /自宅/ })).toEqual([]);
    expect(field('家の名前').value).toBe('新居');
  });

  it('get a name that was changed elsewhere before long', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await open();
    server.users.alice = { password: '', sites: [{ ...HOME, name: '新居' }, PARENTS] };
    await pass(60_000);
    expect(screen.getAllByRole('link', { name: /新居/ }).length).toBeGreaterThan(0);
    await heading('新居の設定');
    expect(field('家の名前').value).toBe('新居');
  });

  it('issue a credential that is shown once', async () => {
    const { user } = await open();
    await user.type(field('新しい認証情報の名前'), 'NAS{Enter}');
    await waitFor(() => expect(text()).toContain('nck_made-up-21'));
    expect(server.changes).toEqual([{ name: ISSUE, body: { name: 'NAS' } }]);
    expect(field('新しい認証情報の名前').value).toBe('');
    await waitFor(() => expect(main().getByRole('heading', { name: /NAS/ })).toBeDefined());
    expect(document.activeElement?.textContent).toMatch(/発行しました/);
  });

  it('revoke a credential only after a question', async () => {
    const { user } = await open();
    await user.click(button('「Raspberry Pi」（番号 1）を失効させる'));
    const question = dialog(/失効させますか/);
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
    expect(document.activeElement?.textContent).toMatch(/失効させました/);
    expect(server.changes).toEqual([{ name: 'DELETE /api/v1/sites/1/collectors/1', body: null }]);
  });

  it('release the device only while no collector is connected', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user } = await open();
    await user.click(button('機器を交換する、外す…'));
    const question = () => dialog('蓄電システムを外しますか');
    const release = () =>
      question().getByRole<HTMLButtonElement>('button', { name: 'この機器を外す' });
    expect(release().disabled).toBe(true);
    expect(question().getByRole('status').textContent).toMatch(/つながっています/);
    expect(question().getByText(/これまでの測定値は、すべて残ります/)).toBeDefined();

    set({ credentials: [{ ...ONLINE, connection: 'offline' }], device: DEVICE });
    await pass(5000);
    expect(release().disabled).toBe(false);
    // It may have come back in the meantime.
    const path = 'DELETE /api/v1/sites/1/devices/5';
    server.overrides.set(path, () => failure(409, 'collector_connected'));
    await user.click(release());
    await waitFor(() =>
      expect(question().getByRole('alert').textContent).toMatch(/先に止めてください/),
    );
    server.overrides.clear();
    await user.click(release());
    await main().findByText(/まだ登録されていません/);
    expect(server.changes).toEqual([{ name: path, body: null }]);
    expect(document.activeElement?.textContent).toMatch(/外しました/);
  });

  it('warn of a collector that is refused, unless another one works', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: Date.parse('2026-12-24T03:00:00Z') });
    const refused_connection = { reason: 'clock_skew', at: '2026-12-24T02:30:00Z' } as const;
    await open({ credentials: [credentialOf()], refused_connection });
    expect(text()).toContain('時計がずれています');
    expect(text()).toContain('11:30');
    set({ credentials: [ONLINE], refused_connection });
    await pass(5000);
    expect(text()).not.toContain('時計がずれています');
  });

  it('end with the session', async () => {
    const { user } = await open();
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
