import { act, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { heading, openApp } from '../test/app';
import { accountOf, FakeServer, failure, json, later, passwordSetOf } from '../test/server';

const ACCOUNT = 'GET /api/v1/account';
const LOOKUP = 'POST /api/v1/password-resets/lookup';
const COMPLETE = 'POST /api/v1/password-resets/complete';
const TOKEN = '0123456789abcdef'.repeat(4);
const LINK = `/password-reset#${TOKEN}`;
const FORM = '新しいパスワードの設定';
const DONE = 'パスワードを設定しました';
const INVALID = 'このリンクは使えません';

let server: FakeServer;

beforeEach(() => {
  server = new FakeServer();
  server.links.set(TOKEN, 'alice');
});

const field = (label: string) => screen.getByLabelText<HTMLInputElement>(label);

async function fill(user: ReturnType<typeof openApp>['user'], password = 'Another-password') {
  await user.type(field('新しいパスワード'), password);
  await user.type(field('新しいパスワード（確認）'), `${password}{Enter}`);
}

describe('the address', () => {
  it('loses the token before anything is known', async () => {
    server.overrides.set(ACCOUNT, later().wait);
    server.overrides.set(LOOKUP, later().wait);
    const { entry, path } = openApp(LINK);
    expect(path()).toBe('/password-reset');
    expect(entry()).not.toContain(TOKEN);
    expect(document.body.innerHTML).not.toContain(TOKEN);
    expect(screen.getByRole('status').textContent).toBe('読み込んでいます…');
  });

  it('can get another link while the page is open', async () => {
    server.links.set('second', 'bob');
    const { user, go, entry } = openApp(LINK);
    await heading(FORM);
    await user.type(field('新しいパスワード'), 'for alice');
    act(() => void go('/password-reset#second'));
    await waitFor(() => expect(field('ユーザー名').value).toBe('bob'));
    expect(field('新しいパスワード').value).toBe('');
    expect(entry()).not.toContain('second');
  });
});

describe('the history', () => {
  it('does not keep the token either', async () => {
    const { user, go, back, path } = openApp('/login');
    await heading('ログイン');
    act(() => void go(LINK));
    await heading(FORM);
    expect(path()).toBe('/password-reset');
    await user.type(field('新しいパスワード'), 'x');
    act(() => back());
    await heading('ログイン');
    expect(path()).toBe('/login');
  });
});

describe('a link', () => {
  it('sets a new password and logs in', async () => {
    const { user, path, store } = openApp(LINK);
    const title = await heading(FORM);
    expect(document.title).toBe(`${FORM} - Nichikon`);
    await waitFor(() => expect(document.activeElement).toBe(title));
    const name = field('ユーザー名');
    expect([name.value, name.autocomplete, name.readOnly]).toEqual(['alice', 'username', true]);
    expect(field('新しいパスワード').autocomplete).toBe('new-password');
    expect(screen.queryByLabelText('現在のパスワード')).toBeNull();
    await fill(user);
    const done = await heading(DONE);
    await waitFor(() => expect(document.activeElement).toBe(done));
    expect(screen.getByText(/alice としてログインしました/)).toBeDefined();
    expect(screen.queryByText(/招待リンク/)).toBeNull();
    expect(server.users.alice?.password).toBe('Another-password');
    expect(store.getState().kind).toBe('in');
    await user.click(screen.getByRole('link', { name: '最初の画面へ' }));
    await heading('自宅');
    expect(path()).toBe('/sites/1');
    // Nothing of a change that the user has asked for here.
    const state = store.getState();
    expect(state.kind === 'in' && state.session.newPassword).toBeNull();
  });

  it('says what has become of invitations, and leads to where to look further', async () => {
    server.withdrawn = [2, 0];
    const { user } = openApp(LINK);
    await heading(FORM);
    await fill(user);
    await heading(DONE);
    expect(screen.getByText(/招待リンク 2 件を取り消しました/)).toBeDefined();
    await user.click(screen.getByRole('link', { name: '「アカウント」を開く' }));
    await heading('アカウント');
    await user.click(screen.getByRole('link', { name: '確認することを見る' }));
    await heading('パスワードの変更');
    const own = screen.getByRole('link', { name: '「自宅」の設定を確認' });
    expect(own.getAttribute('href')).toBe('/sites/1/settings');
  });

  it.each([LINK, '/password-reset', '/password-reset#'])(
    'that does not work says so: %s',
    async (link) => {
      server.links.clear();
      const { user } = openApp(link);
      await heading(INVALID);
      await user.click(screen.getByRole('link', { name: '最初の画面へ' }));
      await heading('ログイン');
      expect(server.count(LOOKUP)).toBe(link === LINK ? 2 : 0);
    },
  );

  it('can be left alone, also without the buttons of a browser', async () => {
    server.user = 'bob';
    const { user, path } = openApp(LINK);
    await heading(FORM);
    await user.click(screen.getByRole('link', { name: '設定せずに最初の画面へ' }));
    await waitFor(() => expect(path()).toBe('/sites/3'));
    expect(server.users.alice?.password).toBe('secret');
  });

  it('can be used up by somebody else meanwhile', async () => {
    const { user } = openApp(LINK);
    await heading(FORM);
    server.links.clear();
    await fill(user);
    await heading(INVALID);
  });

  it('is looked up again when the server is back', async () => {
    server.overrides.set(LOOKUP, () => failure(503, 'unavailable'));
    const { user } = openApp(LINK);
    await heading('リンクを確認できません');
    expect(screen.getByText(/混み合っています/)).toBeDefined();
    server.overrides.clear();
    await user.click(screen.getByRole('button', { name: 'もう一度試す' }));
    await heading(FORM);
  });

  it('works although nobody can say who is logged in', async () => {
    server.overrides.set(ACCOUNT, () => failure(503, 'unavailable'));
    const { user } = openApp(LINK);
    await heading(FORM);
    await fill(user);
    await heading(DONE);
  });
});

describe('the form', () => {
  it('has the same rules as for a change', async () => {
    const { user } = openApp(LINK);
    await heading(FORM);
    await fill(user, 'Abcdef1');
    expect(screen.getByRole('alert').textContent).toMatch(/8 文字以上/);
    expect(server.count(COMPLETE)).toBe(0);
  });

  it('stays if the server cannot be reached', async () => {
    const { user } = openApp(LINK);
    await heading(FORM);
    server.overrides.set(COMPLETE, () => Promise.reject(new TypeError('Failed to fetch')));
    await fill(user);
    await waitFor(() => expect(screen.getByRole('alert').textContent).toMatch(/接続できません/));
    expect(screen.getByRole('alert').textContent).toMatch(/設定できたか確認できませんでした/);
    server.overrides.clear();
    await user.click(screen.getByRole('button', { name: '設定してログイン' }));
    await heading(DONE);
  });

  it('is sent once', async () => {
    const { user } = openApp(LINK);
    await heading(FORM);
    const answer = later();
    server.overrides.set(COMPLETE, answer.wait);
    await fill(user);
    const button = screen.getByRole<HTMLButtonElement>('button', { name: '設定しています…' });
    expect(button.disabled).toBe(true);
    await act(async () => button.form?.requestSubmit());
    expect(server.count(COMPLETE)).toBe(1);
    // Nor does it look as if it had worked.
    expect(button.isConnected && button.disabled).toBe(true);
    answer.answer(json(passwordSetOf(accountOf('alice'))));
    await heading(DONE);
  });
});

describe('somebody else who is logged in', () => {
  it('is named, and replaced only by a success', async () => {
    server.user = 'bob';
    const { user, store } = openApp(LINK);
    await heading(FORM);
    await screen.findByText(/bob がログインしています/);
    server.overrides.set(COMPLETE, () => failure(503, 'unavailable'));
    await fill(user);
    await waitFor(() => expect(screen.getByRole('alert').textContent).not.toBe(''));
    const name = () => {
      const state = store.getState();
      return state.kind === 'in' ? state.session.account.username : null;
    };
    expect(name()).toBe('bob');
    server.overrides.clear();
    await user.click(screen.getByRole('button', { name: '設定してログイン' }));
    await heading(DONE);
    expect(name()).toBe('alice');
  });

  it('is not mentioned if it is the same user', async () => {
    server.user = 'alice';
    const { store } = openApp(LINK);
    await heading(FORM);
    await waitFor(() => expect(store.getState().kind).toBe('in'));
    expect(screen.queryByText(/がログインしています/)).toBeNull();
  });
});
