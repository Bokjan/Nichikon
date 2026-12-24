import { act, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { SessionStore } from '../session/store';
import { heading, openApp } from '../test/app';
import { FakeServer, failure, json, later } from '../test/server';

const CHANGE = 'POST /api/v1/account/password';
const OTHERS = 'DELETE /api/v1/account/sessions';

let server: FakeServer;

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
});

const field = (label: string) => screen.getByLabelText<HTMLInputElement>(label);
const current = () => field('現在のパスワード');
const next = () => field('新しいパスワード');
const repeated = () => field('新しいパスワード（確認）');
const alert = () => screen.getByRole('alert').textContent;

async function openForm() {
  const app = openApp('/account/password');
  await heading('パスワードの変更');
  const fill = async (values: [string, string, string]) => {
    for (const [index, input] of [current(), next(), repeated()].entries()) {
      await app.user.clear(input);
      if (values[index]) await app.user.type(input, values[index]);
    }
    await app.user.click(screen.getByRole('button', { name: '変更する' }));
  };
  return { ...app, fill };
}

describe('the account', () => {
  it('is reached from the menu of a phone, which closes', async () => {
    const { user, path } = openApp('/sites/2');
    await heading('実家');
    await user.click(screen.getByRole('button', { name: 'メニュー' }));
    const menu = screen.getByRole('dialog', { name: 'alice' });
    await user.click(within(menu).getByRole('link', { name: 'アカウント' }));
    const title = await heading('アカウント');
    expect(path()).toBe('/account');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement).toBe(title);
    expect(document.title).toBe('アカウント - Nichikon');
    // The way back is the home that was shown before.
    const [link] = screen.getAllByRole('link', { name: '現在' });
    expect(link?.getAttribute('href')).toBe('/sites/2');
    expect(link?.hasAttribute('aria-current')).toBe(false);
  });

  it('is there for somebody without a home', async () => {
    server.users.alice = { password: 'secret', sites: [] };
    openApp('/account');
    await heading('アカウント');
    expect(within(screen.getByRole('main')).getByText('alice')).toBeDefined();
    expect(screen.queryByRole('link', { name: '現在' })).toBeNull();
  });

  it('needs a login, and is shown after it', async () => {
    server.user = null;
    const { user, path } = openApp('/account');
    await heading('ログイン');
    await user.type(field('ユーザー名'), 'alice');
    await user.type(field('パスワード'), 'secret{Enter}');
    await heading('アカウント');
    expect(path()).toBe('/account');
  });

  it('has a way out', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    await user.click(screen.getByRole('button', { name: 'この端末をログアウト' }));
    await heading('ログイン');
    expect(server.user).toBeNull();
  });
});

describe('the other devices', () => {
  const button = () => screen.getByRole<HTMLButtonElement>('button', { name: /他の端末を|して/ });
  const status = () => within(screen.getByRole('main')).getByRole('status').textContent;

  it('are logged out, and their number is told', async () => {
    server.others = 2;
    const { user } = openApp('/account');
    await heading('アカウント');
    expect(status()).toBe('');
    await user.click(button());
    await waitFor(() => expect(status()).toBe('他の端末のログインを 2 件終了しました。'));
    await user.click(button());
    await waitFor(() => expect(status()).toBe('他にログインしている端末はありませんでした。'));
    expect(server.count(OTHERS)).toBe(2);
    expect(server.user).toBe('alice');
  });

  it('are asked for once at a time, and a failure is told', async () => {
    const answer = later();
    server.overrides.set(OTHERS, answer.wait);
    const { user } = openApp('/account');
    await heading('アカウント');
    await user.click(button());
    await waitFor(() => expect(button().disabled).toBe(true));
    expect(button().textContent).toBe('ログアウトしています…');
    answer.answer(failure(503, 'unavailable'));
    await waitFor(() => expect(alert()).toMatch(/混み合っています/));
    expect(status()).toBe('');
    server.overrides.clear();
    await user.click(button());
    await waitFor(() => expect(status()).toMatch(/ありませんでした/));
    expect(alert()).toBe('');
  });

  it('are logged out although the browser thinks that it is offline', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    window.dispatchEvent(new Event('offline'));
    try {
      await user.click(button());
      await waitFor(() => expect(status()).toMatch(/ありませんでした/));
    } finally {
      window.dispatchEvent(new Event('online'));
    }
  });

  it('include this one if somebody was faster', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    server.user = null;
    await user.click(button());
    await heading('ログイン');
    expect(screen.getByText(/状態が終了しました/)).toBeDefined();
  });
});

describe('the form for a new password', () => {
  it('has fields that password managers recognize', async () => {
    await openForm();
    const name = field('ユーザー名');
    expect([name.autocomplete, name.value, name.readOnly]).toEqual(['username', 'alice', true]);
    expect(current().getAttribute('autocomplete')).toBe('current-password');
    for (const input of [next(), repeated()]) {
      expect(input.getAttribute('autocomplete')).toBe('new-password');
    }
    for (const input of [current(), next(), repeated()]) expect(input.type).toBe('password');
    // If the script fails, nothing must get into the address.
    expect(name.form?.method).toBe('post');
  });

  it('shows what has been typed only if it is asked to', async () => {
    const { user } = await openForm();
    const box = screen.getByRole('checkbox', { name: 'パスワードを表示する' });
    await user.type(next(), 'something');
    await user.click(box);
    for (const input of [current(), next(), repeated()]) {
      expect(input.type).toBe('text');
      expect(input.getAttribute('spellcheck')).toBe('false');
    }
    expect(next().value).toBe('something');
    await user.click(box);
    expect(next().type).toBe('password');
  });

  it('lets passwords be pasted', async () => {
    const { user } = await openForm();
    await user.click(next());
    await user.paste('from a password manager');
    expect(next().value).toBe('from a password manager');
  });

  it('changes the password, says so once, and leaves no password behind', async () => {
    const { fill, user, path, entry, store } = await openForm();
    await fill(['secret', 'another password', 'another password']);
    await heading('アカウント');
    expect(path()).toBe('/account');
    const message = screen.getByText(/パスワードを変更しました/);
    await waitFor(() => expect(document.activeElement).toBe(message));
    expect(server.users.alice?.password).toBe('another password');
    expect(entry()).not.toContain('another');
    expect(store.getState().kind).toBe('in');

    await user.click(screen.getAllByRole('link', { name: '現在' })[0] as HTMLElement);
    await heading('自宅');
    await user.click(screen.getAllByRole('link', { name: 'アカウント' })[0] as HTMLElement);
    await heading('アカウント');
    expect(screen.queryByText(/パスワードを変更しました/)).toBeNull();
  });

  it('checks the new password before anything is sent', async () => {
    const { fill, user } = await openForm();
    await fill(['secret', '123456789', '123456789']);
    expect(alert()).toBe('パスワードは 10 文字以上にしてください。');
    expect(document.activeElement).toBe(next());
    expect(next().getAttribute('aria-invalid')).toBe('true');
    expect(next()).toHaveProperty('selectionEnd', 9);
    // Nine characters, although each of them is a surrogate pair.
    await fill(['secret', '😀'.repeat(9), '😀'.repeat(9)]);
    expect(alert()).toMatch(/10 文字以上/);
    await fill(['secret', 'another password', 'another passwort']);
    expect(alert()).toBe('確認用のパスワードが一致しません。');
    expect(document.activeElement).toBe(repeated());
    expect(next().getAttribute('aria-invalid')).toBe('false');
    expect(server.count(CHANGE)).toBe(0);
    await user.keyboard('another password{Enter}');
    await heading('アカウント');
  });

  it('says that the present password is wrong, and goes on', async () => {
    const { fill, user } = await openForm();
    await fill(['wrong', 'another password', 'another password']);
    await waitFor(() => expect(alert()).toBe('現在のパスワードが違います。'));
    expect(document.activeElement).toBe(current());
    expect(current().getAttribute('aria-invalid')).toBe('true');
    // Selected, so that the next attempt replaces it. The other two are still there.
    await user.keyboard('secret{Enter}');
    await heading('アカウント');
  });

  it.each([
    [() => failure(429, 'too_many_attempts', { 'Retry-After': '61' }), /2 分後に/, false],
    [() => failure(400, 'password_too_long'), /長すぎます/, false],
    [() => failure(503, 'unavailable'), /混み合っています/, true],
    [() => Promise.reject(new TypeError('Failed to fetch')), /接続できません/, true],
  ])('explains other failures', async (answer, text, isInDoubt) => {
    const { fill } = await openForm();
    server.overrides.set(CHANGE, answer);
    await fill(['secret', 'another password', 'another password']);
    await waitFor(() => expect(alert()).toMatch(text));
    // It may have worked although there is no answer.
    expect(/新しいパスワードでログイン/.test(alert() ?? '')).toBe(isInDoubt);
    expect(next().value).toBe('another password');
    const button = screen.getByRole<HTMLButtonElement>('button', { name: '変更する' });
    expect(button.disabled).toBe(false);
  });

  it('is sent once, however often the button is pressed', async () => {
    const answer = later();
    server.overrides.set(CHANGE, answer.wait);
    const { fill } = await openForm();
    await fill(['secret', 'another password', 'another password']);
    const button = screen.getByRole<HTMLButtonElement>('button', { name: '変更しています…' });
    expect(button.disabled).toBe(true);
    await act(async () => button.form?.requestSubmit());
    expect(server.count(CHANGE)).toBe(1);
    // Nor does it look as if it had worked.
    expect(button.isConnected && button.disabled).toBe(true);
    answer.answer(json({ username: 'alice', is_admin: false }));
    await heading('アカウント');
  });

  it('leads to the login if the session has ended meanwhile, and back', async () => {
    const { fill, user, path } = await openForm();
    server.user = null;
    await fill(['secret', 'another password', 'another password']);
    await heading('ログイン');
    await user.type(field('ユーザー名'), 'alice');
    await user.type(field('パスワード'), 'secret{Enter}');
    await heading('パスワードの変更');
    expect(path()).toBe('/account/password');
  });

  it('does not disturb another tab', async () => {
    openApp('/sites/1');
    await heading('自宅');
    const other = new SessionStore();
    const stop = other.start();
    await waitFor(() => expect(other.getState().kind).toBe('in'));
    await act(() => other.changePassword('secret', 'another password'));
    await waitFor(() => expect(server.count('GET /api/v1/account')).toBeGreaterThan(2));
    expect(screen.getByRole('heading', { level: 1, name: '自宅' })).toBeDefined();
    stop();
  });
});
