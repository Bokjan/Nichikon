import { act, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { User } from '../api/client';
import { heading, openApp } from '../test/app';
import { FakeEventSource } from '../test/eventSource';
import { homeLinks } from '../test/page';
import { FakeServer, failure, HOME, invitationOf, PARENTS } from '../test/server';

const SETTINGS = '/sites/1/settings/sharing';
const INVITE = 'POST /api/v1/sites/1/invitations';
const OPEN = 'GET /api/v1/sites/1/invitations';
const BOB = { id: 2, username: 'bob', since: '2026-12-20T00:00:00Z' };

let server: FakeServer;

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
});

const main = () => within(screen.getByRole('main'));
const button = (name: string | RegExp) => main().getByRole<HTMLButtonElement>('button', { name });
const note = () => screen.getByLabelText<HTMLInputElement>('メモ（任意）');
const link = () =>
  main()
    .queryAllByText(/#made-up/)
    .map((code) => code.textContent);
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

describe('the owner of a home', () => {
  it('issues a link that is shown once', async () => {
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText('まだ誰とも共有していません。');
    // Between the field, which is private, and the button.
    const disclosure = main().getByText(/あなたのユーザー名（alice）が表示されます/);
    const { DOCUMENT_POSITION_FOLLOWING: after } = Node;
    expect(note().compareDocumentPosition(disclosure)).toBe(after);
    expect(disclosure.compareDocumentPosition(button('招待リンクを作る'))).toBe(after);
    await user.type(note(), ' 母 ');
    await user.click(button('招待リンクを作る'));
    const done = await main().findByText(/招待リンクを作りました/);
    await waitFor(() => expect(document.activeElement).toBe(done));
    expect(server.changes).toEqual([{ name: INVITE, body: { note: '母' } }]);
    expect(link()).toEqual([`${window.location.origin}/invitation#made-up-101`]);
    expect(screen.getByRole('main').textContent).toMatch(/7日以内に一度だけ/);
    expect(note().value).toBe('');
    const open = await main().findByRole('heading', { name: /母 番号101/ });
    expect(open.closest('li')?.textContent).toMatch(/期限12月31日 9:00/);
    // The next one takes the place of the last, and there is one message.
    await user.click(button('招待リンクを作る'));
    await main().findByRole('heading', { name: /メモなし/ });
    expect(link()).toEqual([`${window.location.origin}/invitation#made-up-102`]);
    expect(main().getAllByText(/招待リンクを作りました/)).toHaveLength(1);
  });

  it('can leave the note empty but not make it too long', async () => {
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText('まだ誰とも共有していません。');
    await user.type(note(), `${'あ'.repeat(51)}{Enter}`);
    expect(screen.getByRole('main').textContent).toMatch(/1～50文字/);
    expect(server.changes).toEqual([]);
    await user.clear(note());
    await user.click(button('招待リンクを作る'));
    await main().findByRole('heading', { name: /メモなし/ });
    expect(server.changes).toEqual([{ name: INVITE, body: { note: null } }]);
  });

  it('is told about the limit', async () => {
    server.overrides.set(INVITE, () => failure(409, 'too_many_invitations'));
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText('まだ誰とも共有していません。');
    await user.click(button('招待リンクを作る'));
    await main().findByText(/上限の20人/);
    server.overrides.set(INVITE, () => failure(409, 'too_many_new_users'));
    await user.click(button('招待リンクを作る'));
    await main().findByText(/30日間に20人まで/);
    expect(link()).toEqual([]);
  });

  it('withdraws an invitation, and its link goes', async () => {
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText('まだ誰とも共有していません。');
    await user.type(note(), '母{Enter}');
    await user.click(await main().findByRole('button', { name: /「母」への招待.*を取り消す/ }));
    await user.click(button('招待を取り消す'));
    await main().findByText('「母」への招待（番号101）を取り消しました。');
    expect(link()).toEqual([]);
    await waitFor(() => expect(server.count(OPEN)).toBeGreaterThan(2));
    // Not a second time in other words, which leave open what has happened.
    expect(main().queryByText(/使われたか取り消されました/)).toBeNull();
    expect(main().queryByRole('heading', { name: '未使用の招待' })).toBeNull();
  });

  it('keeps a link while another invitation is withdrawn', async () => {
    server.invitations = [invitationOf({ note: '父' })];
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText('まだ誰とも共有していません。');
    await user.type(note(), '母{Enter}');
    await main().findByRole('button', { name: /「母」への招待.*を取り消す/ });
    await user.click(button(/「父」への招待.*を取り消す/));
    await user.click(button('招待を取り消す'));
    await main().findByText('「父」への招待（番号7）を取り消しました。');
    expect(link()).toEqual([`${window.location.origin}/invitation#made-up-101`]);
  });

  it('is not told that an invitation was withdrawn if it has been used', async () => {
    server.invitations = [invitationOf({ note: '母' })];
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await user.click(await main().findByRole('button', { name: /を取り消す$/ }));
    server.invitations = [];
    server.viewers = [BOB];
    await user.click(button('招待を取り消す'));
    await main().findByText(/すでに使われたか、取り消されたか/);
    expect(main().queryByText(/を取り消しました/)).toBeNull();
    await main().findByRole('heading', { name: 'bob' });
  });

  it('sees at some time that somebody has joined', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText('まだ誰とも共有していません。');
    await user.click(button('招待リンクを作る'));
    await main().findByText(/#made-up/);
    server.invitations = [];
    server.viewers = [BOB];
    await pass(15_000);
    await main().findByRole('heading', { name: 'bob' });
    expect(link()).toEqual([]);
    expect(screen.getByRole('main').textContent).toMatch(/使われたか取り消されました/);
    expect(main().queryByText(/招待リンクを作りました/)).toBeNull();
  });

  it('ends the sharing with somebody', async () => {
    server.viewers = [BOB, { ...BOB, id: 3, username: 'carol' }];
    server.invitations = [invitationOf()];
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await user.click(await main().findByRole('button', { name: 'bobさんとの共有を解除' }));
    const question = screen.getByRole('dialog', { name: 'bobさんとの共有を解除しますか' });
    expect(question.textContent).toMatch(/「自宅」を見られなくなります/);
    // What has been fetched stays for as long, see `refetchInterval` in the frame.
    expect(question.textContent).toMatch(/開いている画面も、1分以内に/);
    expect(question.textContent).toMatch(/未使用の招待リンクが残っています/);
    await user.click(within(question).getByRole('button', { name: '共有を解除する' }));
    await main().findByText('bobさんとの共有を解除しました。');
    expect(server.changes.map(({ name }) => name)).toEqual(['DELETE /api/v1/sites/1/members/2']);
    await waitFor(() => expect(main().queryByRole('heading', { name: 'bob' })).toBeNull());
    expect(main().getByRole('heading', { name: 'carol' })).toBeDefined();
  });

  it('can go on although the other one has just left', async () => {
    server.viewers = [BOB];
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await user.click(await main().findByRole('button', { name: /との共有を解除$/ }));
    server.viewers = [];
    await user.click(button('共有を解除する'));
    await main().findByText('bobさんとの共有を解除しました。');
  });

  it('is told if the lists cannot be loaded', async () => {
    server.overrides.set(OPEN, () => failure(500, 'internal'));
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText(/共有の状態を表示できません/);
    server.overrides.clear();
    await user.click(button('もう一度試す'));
    await main().findByText('まだ誰とも共有していません。');
  });
});

describe('passing a link on', () => {
  const issue = async (share: unknown) => {
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), share));
    const { user } = openApp(SETTINGS);
    await heading('共有');
    await main().findByText('まだ誰とも共有していません。');
    await user.click(button('招待リンクを作る'));
    await main().findByText(/#made-up/);
    return user;
  };

  it('uses the other applications of the device', async () => {
    const share = vi.fn(async () => {});
    const user = await issue({ share });
    await user.click(button('ほかのアプリで送る…'));
    expect(share).toHaveBeenCalledWith({
      text: expect.stringContaining('「自宅」'),
      url: `${window.location.origin}/invitation#made-up-101`,
    });
  });

  it('says nothing if the user has thought better of it', async () => {
    const share = async () => {
      throw new DOMException('', 'AbortError');
    };
    const user = await issue({ share });
    await user.click(button('ほかのアプリで送る…'));
    expect(main().queryByText(/開けませんでした/)).toBeNull();
  });

  it('leads to the copy if it fails', async () => {
    const share = async () => {
      throw new DOMException('', 'NotAllowedError');
    };
    const user = await issue({ share });
    await user.click(button('ほかのアプリで送る…'));
    await main().findByText(/リンクをコピーして送ってください/);
  });

  it.each([
    ['http://localhost:8080/', true],
    ['http://192.0.2.1:8080/', false],
  ])('warns that nobody else can open it: %s', async (url, isLocal) => {
    const { jsdom } = globalThis as unknown as {
      jsdom: { reconfigure: (to: { url: string }) => void };
    };
    const before = window.location.href;
    jsdom.reconfigure({ url });
    try {
      await issue({});
      expect(link()).toEqual([`${url}invitation#made-up-101`]);
      const warning = main().queryByText(/このコンピューターでしか使えません。ほかの端末/);
      expect(warning !== null).toBe(isLocal);
    } finally {
      jsdom.reconfigure({ url: before });
    }
  });

  it('is only a copy where there is nothing else', async () => {
    await issue({});
    expect(main().queryByRole('button', { name: /ほかのアプリ/ })).toBeNull();
    expect(button('招待リンクをコピー')).toBeDefined();
  });
});

describe('a viewer', () => {
  it('leaves a home', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    expect(main().getByText('所有者：carolさん')).toBeDefined();
    await user.click(button('「実家」の共有から抜ける'));
    await user.click(button('共有から抜ける'));
    const done = await main().findByText('「実家」の共有から抜けました。');
    await waitFor(() => expect(document.activeElement).toBe(done));
    expect(server.changes.map(({ name }) => name)).toEqual(['DELETE /api/v1/sites/2/membership']);
    expect(main().queryByRole('heading', { name: '共有されている住まい' })).toBeNull();
    // Only the own home is left, so there is nothing to choose from.
    expect(screen.queryByRole('navigation', { name: '住まい' })).toBeNull();
  });

  it('is told why a home is gone while it is shown', async () => {
    openApp('/sites/2');
    await heading('実家');
    server.users.alice = { password: '', sites: [HOME] };
    act(() => FakeEventSource.last.refuse());
    await heading('「実家」の共有が終了しました');
    // The answer does not change when the new list has come.
    await waitFor(() => expect(screen.queryByRole('navigation', { name: '住まい' })).toBeNull());
    await heading('「実家」の共有が終了しました');
  });

  it('is told the same in the history', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    openApp('/sites/2/history');
    await waitFor(() => expect(screen.getAllByText('実家').length).toBeGreaterThan(0));
    server.users.alice = { password: '', sites: [HOME] };
    await pass(60_000);
    await heading('「実家」の共有が終了しました');
  });

  it('can tell two homes with the same name apart', async () => {
    const other = { ...PARENTS, id: 3, shared_by: 'dave' };
    server.users.alice = { password: '', sites: [HOME, PARENTS, other] };
    openApp('/');
    await heading('自宅');
    const names = homeLinks().map((link) => link.textContent);
    expect(new Set(names)).toEqual(new Set(['自宅 ', '実家 共有carolさん', '実家 共有daveさん']));
  });
});

describe('an administrator', () => {
  const USERS: User[] = [
    {
      id: 1,
      username: 'alice',
      is_admin: true,
      created_at: '2026-12-01T00:00:00Z',
      invited_by: null,
    },
    {
      id: 2,
      username: 'bob',
      is_admin: false,
      created_at: '2026-12-02T00:00:00Z',
      invited_by: 'alice',
    },
  ];

  beforeEach(() => {
    server.admins.add('alice');
    server.accounts = USERS;
  });

  it('finds the screen in the menu', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    const [first] = screen.getAllByRole('link', { name: 'サーバーの管理' });
    await user.click(first as HTMLElement);
    await heading('サーバーの管理');
    expect(main().getByRole('link', { name: /^ユーザー \d/ }).textContent).toMatch(
      /^ユーザー 2人$/,
    );
    // Nothing waits to be used.
    expect(main().getByRole('link', { name: /^ユーザーを招待/ }).textContent).toBe(
      'ユーザーを招待 ',
    );
    await user.click(main().getByRole('link', { name: /^ユーザー \d/ }));
    await heading('ユーザー');
    expect(screen.getByRole('main').textContent).toMatch(/alice 管理者/);
    const texts = ['alice', 'bob'].map(
      (name) => main().getByRole('heading', { name: new RegExp(name) }).nextSibling?.textContent,
    );
    expect(texts).toEqual([
      '2026年12月1日（火）に登録',
      '2026年12月2日（水）に登録（aliceさんが招待）',
    ]);
  });

  it('may not be one any more', async () => {
    server.overrides.set('GET /api/v1/admin/users', () => failure(403, 'not_admin'));
    openApp('/admin');
    await heading('ページが見つかりません');
  });

  it('invites somebody to the server', async () => {
    const colleague = invitationOf({ id: 3, note: '同僚', issued_by: 'root' });
    server.invitations = [colleague];
    const { user } = openApp('/admin');
    await heading('サーバーの管理');
    const row = main().getByRole('link', { name: /^ユーザーを招待/ });
    expect(row.textContent).toMatch(/^ユーザーを招待 招待中1件$/);
    await user.click(row);
    await heading('ユーザーを招待');
    const listed = main().getByRole('heading', { name: /同僚/ }).closest('li');
    expect(listed?.textContent).toMatch(/作った人root/);
    await user.type(note(), '友人{Enter}');
    await main().findByText(/招待リンクを作りました/);
    expect(link()).toEqual([`${window.location.origin}/invitation#made-up-101`]);
    await user.click(button(/「同僚」への招待.*を取り消す/));
    const question = screen.getByRole('dialog', { name: /「同僚」への招待/ });
    await user.click(within(question).getByRole('button', { name: '招待を取り消す' }));
    await main().findByText('「同僚」への招待（番号3）を取り消しました。');
    expect(server.changes.at(-1)?.name).toBe('DELETE /api/v1/admin/invitations/3');
  });

  it('issues a link for a new password', async () => {
    const { user } = openApp('/admin/users');
    await heading('ユーザー');
    await user.click(button('bobさんのパスワードの再設定'));
    const question = screen.getByRole('dialog', { name: 'bobさんの再設定リンクを作りますか' });
    expect(question.textContent).toMatch(/すべてログアウトされます/);
    await user.click(within(question).getByRole('button', { name: '再設定リンクを作る' }));
    const done = await main().findByText(/bobさんの再設定リンクを作りました/);
    await waitFor(() => expect(document.activeElement).toBe(done));
    expect(link()).toEqual([`${window.location.origin}/password-reset#made-up-101`]);
    expect(server.changes.at(-1)?.name).toBe('POST /api/v1/admin/users/2/password-reset');
    // Unlike an invitation, it stays there after that.
    expect(screen.getByRole('main').textContent).toMatch(
      /使われたかどうかは、この画面では分かりません/,
    );
  });

  it('sees at some time that somebody has accepted', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    server.invitations = [invitationOf({ note: '友人' })];
    const { user } = openApp('/admin/users');
    await heading('ユーザー');
    const [first] = USERS;
    server.accounts = [...USERS, { ...(first as User), id: 3, username: 'friend' }];
    server.invitations = [];
    await pass(14_000);
    expect(main().queryByRole('heading', { name: /friend/ })).toBeNull();
    await pass(1000);
    await main().findByRole('heading', { name: /friend/ });
    await user.click(main().getByRole('link', { name: 'サーバーの管理' }));
    await heading('サーバーの管理');
    expect(main().getByRole('link', { name: /^ユーザーを招待/ }).textContent).not.toMatch(/招待中/);
  });

  it('has no other parts', async () => {
    openApp('/admin/other');
    await heading('ページが見つかりません');
  });

  it.each(['/admin', '/admin/users', '/admin/invitations'])('is needed for %s', async (path) => {
    server.admins.clear();
    openApp(path);
    await heading('ページが見つかりません');
    expect(server.count('GET /api/v1/admin/users')).toBe(0);
  });

  it('is told if the screen cannot be loaded', async () => {
    server.overrides.set('GET /api/v1/admin/users', () => failure(500, 'internal'));
    const { user } = openApp('/admin');
    await heading('管理画面を表示できません');
    server.overrides.clear();
    await user.click(button('もう一度試す'));
    await heading('サーバーの管理');
  });
});
