import { act, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { heading, openApp } from '../test/app';
import { FakeServer, failure, HOME, json, later, PARENTS } from '../test/server';

const ACCOUNT = 'GET /api/v1/account';
const LOOKUP = 'POST /api/v1/invitations/lookup';
const ACCEPT = 'POST /api/v1/invitations/accept';
const TOKEN = '0123456789abcdef'.repeat(4);
const LINK = `/invitation#${TOKEN}`;
const TITLE = '「山の家」への招待';
const INVALID = 'この招待リンクは使えません';
const PASSWORD = 'Another-password';
const SITE = { ...HOME, id: 5, name: '山の家' };

let server: FakeServer;

beforeEach(() => {
  server = new FakeServer();
  server.invited.set(TOKEN, { invited_by: 'alice', site: SITE });
});

type User = ReturnType<typeof openApp>['user'];
const field = (label: string) => screen.getByLabelText<HTMLInputElement>(label);
const button = (name: string) => screen.getByRole<HTMLButtonElement>('button', { name });
const alert = () => screen.getByRole('alert').textContent;

async function fill(user: User, username = 'dave', password = PASSWORD) {
  await user.type(field('ユーザー名'), username);
  await user.type(field('パスワード'), password);
  await user.type(field('パスワード（確認）'), `${password}{Enter}`);
}

describe('the address', () => {
  it.each(['checking', 'known'])('loses the token at once: %s', async (state) => {
    if (state === 'checking') server.overrides.set(ACCOUNT, later().wait);
    server.overrides.set(LOOKUP, later().wait);
    const { entry, path } = openApp(LINK);
    expect(path()).toBe('/invitation');
    expect(entry()).not.toContain(TOKEN);
    expect(document.body.innerHTML).not.toContain(TOKEN);
    await screen.findByText('読み込んでいます…');
  });

  it('can get another link while the page is open', async () => {
    server.invited.set('second', { invited_by: 'bob', site: { ...SITE, name: '海の家' } });
    const { user, go, entry } = openApp(LINK);
    await heading(TITLE);
    await user.type(field('ユーザー名'), 'dave');
    act(() => void go('/invitation#second'));
    await heading('「海の家」への招待');
    expect(field('ユーザー名').value).toBe('');
    expect(entry()).not.toContain('second');
  });
});

it.each([null, 'bob'])('can be left alone by %s', async (name) => {
  server.user = name;
  const { user, path } = openApp(LINK);
  await heading(TITLE);
  await user.click(screen.getByRole('link', { name: '参加せずに最初の画面へ' }));
  await waitFor(() => expect(path()).toBe(name ? '/sites/3' : '/login'));
  expect(server.count(ACCEPT)).toBe(0);
  expect(server.invited.size).toBe(1);
});

describe('somebody without an account', () => {
  it('creates one and sees the home', async () => {
    const { user, path, store } = openApp(LINK);
    const title = await heading(TITLE);
    await waitFor(() => expect(document.activeElement).toBe(title));
    expect(document.title).toBe(`${TITLE} - Nichikon`);
    expect(screen.getByText(/alice さんから「山の家」に招待されています/)).toBeDefined();
    expect(screen.getByText(/まで使えます/)).toBeDefined();
    expect(screen.getByText(/alice さんにも表示されます/)).toBeDefined();
    const name = field('ユーザー名');
    expect([name.type, name.autocomplete, name.getAttribute('autocapitalize')]).toEqual([
      'text',
      'username',
      'none',
    ]);
    const hint = document.getElementById(name.getAttribute('aria-describedby') ?? '');
    expect(hint?.textContent).toMatch(/大文字と小文字は区別されます/);
    for (const label of ['パスワード', 'パスワード（確認）']) {
      expect(field(label).autocomplete).toBe('new-password');
    }
    // Exactly as it is typed, except for the space of a keyboard's suggestion.
    await fill(user, 'Dave ');
    await heading('山の家');
    expect(path()).toBe('/sites/5');
    expect(server.users.Dave?.password).toBe(PASSWORD);
    const state = store.getState();
    expect(state.kind === 'in' && state.session.account.username).toBe('Dave');
  });

  it('is led to adding a home if the invitation is only for the server', async () => {
    server.invited.set(TOKEN, { invited_by: 'admin', site: null });
    const { user } = openApp(LINK);
    await heading('Nichikon への招待');
    expect(screen.getByText(/admin さんから Nichikon に招待されています/)).toBeDefined();
    expect(screen.queryByRole('button', { name: /アカウントをお持ちの/ })).toBeNull();
    await fill(user);
    await heading('住まいを追加');
  });

  it('is told that an account needs no invitation to the server', async () => {
    server.invited.set(TOKEN, { invited_by: 'admin', site: null });
    const { user } = openApp(LINK);
    await heading('Nichikon への招待');
    expect(screen.getByText(/アカウントをお持ちなら、この招待は不要です/)).toBeDefined();
    await user.click(screen.getByRole('link', { name: 'アカウントをお持ちの方はログイン' }));
    await heading('ログイン');
    expect(server.invited.size).toBe(1);
  });

  it('is not told so about a home, for which it takes both', async () => {
    openApp(LINK);
    await heading(TITLE);
    expect(screen.queryByText(/この招待は不要です/)).toBeNull();
  });

  it('does not come back to the used link with the button of the browser', async () => {
    const { user, go, back, path } = openApp('/login');
    await heading('ログイン');
    act(() => void go(LINK));
    await heading(TITLE);
    await fill(user);
    await heading('山の家');
    act(() => back());
    // From there, to the first home, since somebody is logged in now.
    await waitFor(() => expect(path()).not.toBe('/invitation'));
    await heading('山の家');
  });

  it('may be logged in already if the answer was lost', async () => {
    const { user, store } = openApp(LINK);
    await heading(TITLE);
    server.overrides.set(ACCEPT, () => {
      server.users.dave = { password: PASSWORD, sites: [{ ...SITE, role: 'viewer' }] };
      server.user = 'dave';
      return failure(503, 'unavailable');
    });
    await fill(user);
    await screen.findByText(/dave としてログインしています/);
    expect(store.getState().kind).toBe('in');
  });

  it.each([
    ['', PASSWORD, /ユーザー名を入力/, 'ユーザー名'],
    ['あ', PASSWORD, /半角の英数字/, 'ユーザー名'],
    ['a b', PASSWORD, /半角の英数字/, 'ユーザー名'],
    ['x'.repeat(255), PASSWORD, /半角の英数字/, 'ユーザー名'],
    ['dave', 'Abcdef1', /8 文字以上/, 'パスワード'],
    ['bob', PASSWORD, /すでに使われています/, 'ユーザー名'],
  ])('can correct %s, %s', async (username, password, text, label) => {
    const { user } = openApp(LINK);
    await heading(TITLE);
    if (username) act(() => field('ユーザー名').focus());
    if (username) await user.paste(username);
    await user.type(field('パスワード'), password);
    await user.type(field('パスワード（確認）'), `${password}{Enter}`);
    await waitFor(() => expect(alert()).toMatch(text));
    expect(document.activeElement).toBe(field(label));
    expect(field(label).getAttribute('aria-invalid')).toBe('true');
    // The link is as good as before.
    await user.clear(field('ユーザー名'));
    await user.clear(field('パスワード'));
    await user.clear(field('パスワード（確認）'));
    await fill(user);
    await heading('山の家');
  });

  it('sends the form once', async () => {
    const { user } = openApp(LINK);
    await heading(TITLE);
    const answer = later();
    server.overrides.set(ACCEPT, answer.wait);
    await fill(user);
    await act(async () => button('作っています…').form?.requestSubmit());
    expect(server.count(ACCEPT)).toBe(1);
    answer.answer(failure(409, 'username_taken'));
    await waitFor(() => expect(alert()).toMatch(/すでに使われています/));
  });

  it('learns that an answer which was lost may have been a success', async () => {
    const { user } = openApp(LINK);
    await heading(TITLE);
    server.overrides.set(ACCEPT, () => {
      server.invited.clear();
      return Promise.reject(new TypeError('Failed to fetch'));
    });
    await fill(user);
    await waitFor(() => expect(alert()).toMatch(/作れたか確認できませんでした/));
    server.overrides.clear();
    await user.click(button('アカウントを作って参加'));
    await heading('この招待はすでに使われています');
    expect(screen.getByText(/入力したユーザー名とパスワードでログイン/)).toBeDefined();
    await user.click(screen.getByRole('link', { name: '最初の画面へ' }));
    await heading('ログイン');
  });
});

describe('somebody with an account', () => {
  it('logs in and then adds the home', async () => {
    const { user, path } = openApp(LINK);
    await heading(TITLE);
    await user.click(button('アカウントをお持ちの方はログイン'));
    await heading('ログインして参加');
    await user.type(field('ユーザー名'), 'bob');
    await user.type(field('パスワード'), 'wrong{Enter}');
    await waitFor(() => expect(alert()).toMatch(/違います/));
    await user.clear(field('パスワード'));
    await user.type(field('パスワード'), 'hidden{Enter}');
    const title = await heading(TITLE);
    await waitFor(() => expect(document.activeElement).toBe(title));
    expect(screen.getByText(/bob としてログインしています/)).toBeDefined();
    // Not before the user has said so.
    expect(server.count(ACCEPT)).toBe(0);
    await user.click(button('この住まいを追加'));
    await heading('山の家');
    expect(path()).toBe('/sites/5');
    expect(server.users.bob?.sites).toHaveLength(2);
  });

  it('can go back to the form for a new one', async () => {
    const { user } = openApp(LINK);
    await heading(TITLE);
    await user.click(button('アカウントをお持ちの方はログイン'));
    await heading('ログインして参加');
    await user.click(button('アカウントを新しく作る'));
    await heading(TITLE);
  });

  it('adds the home although the list from before does not have it', async () => {
    server.user = 'bob';
    const { user, go, path } = openApp('/');
    await heading('別荘');
    act(() => void go(LINK));
    await heading(TITLE);
    const list = later();
    server.overrides.set('GET /api/v1/sites', list.wait);
    await user.click(button('この住まいを追加'));
    await waitFor(() => expect(path()).toBe('/sites/5'));
    await screen.findByText('読み込んでいます…');
    expect(screen.queryByRole('heading', { name: '住まいが見つかりません' })).toBeNull();
    server.overrides.clear();
    list.answer(json({ sites: server.users.bob?.sites }));
    await heading('山の家');
  });

  it('can change to another one', async () => {
    server.user = 'bob';
    const { user, store } = openApp(LINK);
    await heading(TITLE);
    await user.click(button('ログアウトして別のアカウントで参加'));
    await waitFor(() => expect(store.getState().kind).toBe('out'));
    await screen.findByRole('heading', { name: 'アカウントを作る' });
    await fill(user);
    await heading('山の家');
    expect(server.user).toBe('dave');
    expect(server.users.bob?.sites).toHaveLength(1);
  });

  it('is told if there is nothing to gain', async () => {
    server.user = 'alice';
    server.invited.set(TOKEN, { invited_by: 'alice', site: HOME });
    const { user, path } = openApp(LINK);
    await heading('「自宅」への招待');
    expect(screen.getByText(/すでに見られます。この招待は未使用/)).toBeDefined();
    expect(screen.queryByRole('button', { name: 'この住まいを追加' })).toBeNull();
    await user.click(button('最初の画面へ'));
    await waitFor(() => expect(path()).toBe('/sites/1'));
    expect(server.invited.size).toBe(1);
  });

  it('is told the same about an invitation to the server', async () => {
    server.user = 'bob';
    server.invited.set(TOKEN, { invited_by: 'admin', site: null });
    openApp(LINK);
    await heading('Nichikon への招待');
    expect(screen.getByText(/すでに Nichikon を使えます/)).toBeDefined();
  });

  it('is not taken for somebody who has logged in in another tab', async () => {
    server.user = 'bob';
    const { user } = openApp(LINK);
    await heading(TITLE);
    server.user = 'alice';
    await user.click(button('この住まいを追加'));
    await screen.findByText(/alice としてログインしています/);
    // Said above the page for the other one, whose button is where the last one was.
    const reason = screen.getByText(/ほかのユーザーがログインしました.*招待リンクは未使用/);
    await waitFor(() => expect(document.activeElement).toBe(reason));
    const place = reason.compareDocumentPosition(button('この住まいを追加'));
    expect(place).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(server.users.alice?.sites).toEqual([HOME, PARENTS]);
    expect(server.users.bob?.sites).toHaveLength(1);
    await user.click(button('この住まいを追加'));
    await heading('山の家');
  });

  it('does not see what is true for the one before', async () => {
    server.user = 'alice';
    server.invited.set(TOKEN, { invited_by: 'alice', site: HOME });
    const { store } = openApp(LINK);
    await screen.findByText(/すでに見られます/);
    server.user = 'bob';
    const answer = later();
    server.overrides.set(LOOKUP, answer.wait);
    await act(() => store.check());
    expect(screen.queryByText(/すでに見られます/)).toBeNull();
    server.overrides.clear();
    const invited = { site_name: '自宅', invited_by: 'alice', already_member: false };
    answer.answer(json({ ...invited, expires_at: '2026-12-31T00:00:00Z' }));
    await screen.findByText(/bob としてログインしています/);
  });

  it('can log in again if the session has ended', async () => {
    server.user = 'bob';
    const { user } = openApp(LINK);
    await heading(TITLE);
    server.user = null;
    await user.click(button('この住まいを追加'));
    await screen.findByRole('heading', { name: 'アカウントを作る' });
    expect(screen.getByText(/もう一度ログインしてください.*未使用/)).toBeDefined();
    expect(server.invited.size).toBe(1);
  });

  it('is not told twice if the same user is still logged in', async () => {
    server.user = 'bob';
    const { user } = openApp(LINK);
    await heading(TITLE);
    const checks = server.count(ACCOUNT);
    server.overrides.set(ACCEPT, () => failure(409, 'other_user'));
    await user.click(button('この住まいを追加'));
    await waitFor(() => expect(server.count(ACCOUNT)).toBe(checks + 1));
    await waitFor(() => expect(alert()).toMatch(/ほかのユーザーがログインしました/));
    // That would be for somebody else.
    expect(screen.queryByText(/招待リンクは未使用/)).toBeNull();
  });

  it('is not asked to log in after that has been done', async () => {
    server.user = 'bob';
    const { user } = openApp(LINK);
    await heading(TITLE);
    server.user = null;
    await user.click(button('この住まいを追加'));
    await screen.findByText(/もう一度ログインしてください/);
    await user.click(button('アカウントをお持ちの方はログイン'));
    await user.type(field('ユーザー名'), 'bob');
    await user.type(field('パスワード'), `${server.users.bob?.password}{Enter}`);
    await screen.findByText(/bob としてログインしています/);
    expect(screen.queryByText(/もう一度ログインしてください/)).toBeNull();
  });

  it('is told if the home has been added elsewhere meanwhile', async () => {
    server.user = 'bob';
    const { user } = openApp(LINK);
    await heading(TITLE);
    server.users.bob?.sites.push({ ...SITE, role: 'viewer' });
    await user.click(button('この住まいを追加'));
    await screen.findByText(/すでに見られます。この招待は未使用/);
    expect(screen.queryByRole('button', { name: 'この住まいを追加' })).toBeNull();
  });

  it('learns that an answer which was lost may have been a success', async () => {
    server.user = 'bob';
    const { user } = openApp(LINK);
    await heading(TITLE);
    server.overrides.set(ACCEPT, () => {
      server.invited.clear();
      return failure(503, 'unavailable');
    });
    await user.click(button('この住まいを追加'));
    await waitFor(() => expect(alert()).toMatch(/追加できたか確認できませんでした/));
    server.overrides.clear();
    await user.click(button('この住まいを追加'));
    await heading('この招待はすでに使われています');
  });
});

describe('a link', () => {
  it.each([LINK, '/invitation', '/invitation#'])('that does not work says so: %s', async (link) => {
    server.invited.clear();
    const { user } = openApp(link);
    await heading(INVALID);
    await user.click(screen.getByRole('link', { name: '最初の画面へ' }));
    await heading('ログイン');
  });

  it('can be used up by somebody else meanwhile', async () => {
    const { user } = openApp(LINK);
    await heading(TITLE);
    server.invited.clear();
    await fill(user);
    await heading(INVALID);
  });

  it('is looked up again when the server is back', async () => {
    server.overrides.set(LOOKUP, () => failure(503, 'unavailable'));
    const { user } = openApp(LINK);
    await heading('招待を確認できません');
    server.overrides.clear();
    await user.click(button('もう一度試す'));
    await heading(TITLE);
  });

  it('waits until the server can say who is logged in', async () => {
    server.overrides.set(ACCOUNT, () => failure(503, 'unavailable'));
    const { user } = openApp(LINK);
    await heading('表示できません');
    server.overrides.set(ACCOUNT, () => json({ username: 'bob', is_admin: false }));
    server.user = 'bob';
    await user.click(button('もう一度試す'));
    await heading(TITLE);
  });
});
