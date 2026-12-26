import { act, cleanup, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../session/store';
import { heading, openApp } from '../test/app';
import {
  accountOf,
  FakeServer,
  failure,
  json,
  later,
  PARENTS,
  passwordSetOf,
} from '../test/server';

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
  it('is reached from the top of a phone at once', async () => {
    const { user, path } = openApp('/sites/2');
    await heading('実家');
    const link = screen.getByRole('link', { name: 'アカウント（alice）' });
    expect(link.hasAttribute('aria-current')).toBe(false);
    await user.click(link);
    const title = await heading('アカウント');
    expect(path()).toBe('/account');
    expect(link.getAttribute('aria-current')).toBe('page');
    await waitFor(() => expect(document.activeElement).toBe(title));
    expect(document.title).toBe('アカウント - Nichikon');
    // The way back is the home that was shown before.
    const [present] = screen.getAllByRole('link', { name: '現在' });
    expect(present?.getAttribute('href')).toBe('/sites/2');
    expect(present?.hasAttribute('aria-current')).toBe(false);
  });

  it('leads an administrator to the server, and back', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    const main = () => within(screen.getByRole('main'));
    const row = () => main().queryByRole('link', { name: 'サーバーの管理' });
    expect(row()).toBeNull();
    cleanup();
    server.admins.add('alice');
    server.overrides.set('GET /api/v1/admin/users', () => json({ users: [] }));
    server.overrides.set('GET /api/v1/admin/invitations', () => json({ invitations: [] }));
    openApp('/account');
    await heading('アカウント');
    await user.click(row() as HTMLElement);
    await heading('サーバーの管理');
    await user.click(main().getByRole('link', { name: 'アカウント' }));
    await heading('アカウント');
    expect(document.activeElement).toBe(row());
    // From the side of a wide screen, there is nothing to go back to.
    await user.click(screen.getAllByRole('link', { name: 'サーバーの管理' })[0] as HTMLElement);
    await heading('サーバーの管理');
    expect(main().queryByRole('link', { name: 'アカウント' })).toBeNull();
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
    await user.click(screen.getByRole('button', { name: 'この端末からログアウト' }));
    await heading('ログイン');
    expect(server.user).toBeNull();
  });
});

describe('light and dark', () => {
  it('can be chosen for this browser', async () => {
    const { user } = openApp('/account');
    await heading('アカウント');
    const choices = within(screen.getByRole('group', { name: '外観' }));
    const chosen = () => choices.getByRole('button', { pressed: true }).textContent;
    expect(chosen()).toBe('自動');
    await user.click(choices.getByRole('button', { name: 'ダーク' }));
    expect(chosen()).toBe('ダーク');
    expect(localStorage.getItem('nichikon.appearance')).toBe('dark');
    // It is about what is seen, not about who is logged in.
    expect(server.requests.some((one) => /^(POST|PUT|PATCH)/.test(one))).toBe(false);
  });
});

describe('the password', () => {
  const screenText = () => screen.getByRole('main').textContent;
  const row = () => screen.getByRole('link', { name: /^パスワード/ });

  it('has a date, and nothing more if the user has set it', async () => {
    vi.stubEnv('TZ', 'Asia/Tokyo');
    const { user } = openApp('/account');
    await heading('アカウント');
    expect(row().textContent).toBe('パスワード 2026年12月1日（火）に設定');
    expect(screenText()).not.toMatch(/再設定リンク|可能性/);
    await user.click(row());
    await heading('パスワードの変更');
    expect(screenText()).toMatch(/設定日時：2026年12月1日（火） 20:15/);
    expect(screenText()).not.toMatch(/再設定リンク|可能性/);
  });

  it.each([false, true])('says which links go with it (administrator: %s)', async (isAdmin) => {
    if (isAdmin) server.admins.add('alice');
    openApp('/account/password');
    await heading('パスワードの変更');
    const text = isAdmin
      ? /未使用の招待リンクと再設定リンクも取り消されます/
      : /未使用の招待リンクも取り消されます/;
    // Before the button, where it can still make a difference.
    const button = screen.getByRole('button', { name: '変更する' });
    const order = screen.getByText(text).compareDocumentPosition(button);
    expect(order).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  });

  it('may have been set by somebody else if that was done with a link', async () => {
    server.withLink.add('alice');
    const { user } = openApp('/account');
    await heading('アカウント');
    expect(screenText()).toMatch(/再設定リンクで設定されています/);
    expect(screenText()).toMatch(/ほかの人がこのアカウントに入った可能性/);
    await user.click(screen.getByRole('link', { name: '確認することを見る' }));
    await heading('パスワードの変更');
    expect(screenText()).toMatch(/管理者が作った再設定リンクが使われました/);
    expect(screenText()).toMatch(/ほかの人がこのアカウントに入った可能性/);
    expect(screenText()).toMatch(/共有している相手とコレクターの認証情報に、心当たりのないもの/);
    // Only the own home. That of somebody else is not for the user to look after.
    const links = within(screen.getByRole('main')).getAllByRole('link');
    expect(links.map((link) => link.textContent)).toEqual(['アカウント', '「自宅」の設定を確認']);
  });

  it('has nothing to do with sharing for somebody without a home', async () => {
    server.withLink.add('alice');
    server.users.alice = { password: 'secret', sites: [PARENTS] };
    openApp('/account/password');
    await heading('パスワードの変更');
    expect(screenText()).toMatch(/再設定リンクが使われました/);
    expect(screenText()).not.toMatch(/共有|認証情報/);
  });

  it.each([
    [0, 0, 'パスワードを変更しました。ほかの端末からはログアウトしました。'],
    [3, 0, /ログアウトしました。未使用の招待リンク3件を取り消しました/],
    [0, 1, /ログアウトしました。未使用の再設定リンク1件を取り消しました/],
    [3, 1, /未使用の招待リンク3件と再設定リンク1件を取り消しました/],
  ])('says after a change that %i and %i links are gone', async (invitations, resets, text) => {
    server.withdrawn = [invitations, resets];
    server.withLink.add('alice');
    const { fill } = await openForm();
    await fill(['secret', 'Another-password', 'Another-password']);
    await heading('アカウント');
    await waitFor(() => expect(document.activeElement).toBe(screen.getByText(text)));
    expect(screenText()).not.toMatch(/再設定リンクで設定/);
  });
});

describe('the other devices', () => {
  const button = () =>
    screen.getByRole<HTMLButtonElement>('button', { name: /ほかの端末から|して/ });
  const status = () => {
    const group = screen.getByRole('region', { name: 'ログアウト' });
    return within(group).getByRole('status').textContent;
  };

  it('are logged out, and their number is told', async () => {
    server.others = 2;
    const { user } = openApp('/account');
    await heading('アカウント');
    expect(status()).toBe('');
    await user.click(button());
    await waitFor(() => expect(status()).toBe('ほかの端末からログアウトしました（2件）。'));
    await user.click(button());
    await waitFor(() => expect(status()).toBe('ほかにログイン中の端末はありませんでした。'));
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
    expect(screen.getByText(/ログアウトされました/)).toBeDefined();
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
    await fill(['secret', 'Another-password', 'Another-password']);
    await heading('アカウント');
    expect(path()).toBe('/account');
    const message = screen.getByText(/パスワードを変更しました/);
    await waitFor(() => expect(document.activeElement).toBe(message));
    expect(server.users.alice?.password).toBe('Another-password');
    expect(entry()).not.toContain('another');
    expect(store.getState().kind).toBe('in');

    await user.click(screen.getAllByRole('link', { name: '現在' })[0] as HTMLElement);
    await heading('自宅');
    await user.click(screen.getAllByRole('link', { name: 'alice アカウント' })[0] as HTMLElement);
    await heading('アカウント');
    expect(screen.queryByText(/パスワードを変更しました/)).toBeNull();
  });

  it('checks the new password before anything is sent', async () => {
    const { fill, user } = await openForm();
    await fill(['secret', 'Abcdef1', 'Abcdef1']);
    expect(alert()).toBe('パスワードは8文字以上にしてください。');
    expect(document.activeElement).toBe(next());
    expect(next().getAttribute('aria-invalid')).toBe('true');
    expect(next()).toHaveProperty('selectionEnd', 7);
    await fill(['secret', 'abcdefg1', 'abcdefg1']);
    expect(alert()).toBe('あと1種類必要です。大文字か記号を加えてください。');
    await fill(['secret', 'Abcdef1!　', 'Abcdef1!　']);
    expect(alert()).toMatch(/スペースは使えません/);
    expect(next().value).toBe('Abcdef1!　');
    await fill(['secret', 'Another-password', 'Another-passwort']);
    expect(alert()).toBe('確認用のパスワードが一致しません。');
    expect(document.activeElement).toBe(repeated());
    expect(next().getAttribute('aria-invalid')).toBe('false');
    expect(server.count(CHANGE)).toBe(0);
    await user.keyboard('Another-password{Enter}');
    await heading('アカウント');
  });

  it('does not send an empty present password, which would count as a wrong one', async () => {
    const { fill } = await openForm();
    await fill(['', 'Another-password', 'Another-password']);
    expect(alert()).toBe('現在のパスワードを入力してください。');
    expect(document.activeElement).toBe(current());
    expect(server.count(CHANGE)).toBe(0);
  });

  it('says what a password has to be like before anything is typed', async () => {
    await openForm();
    const hint = document.getElementById(next().getAttribute('aria-describedby') ?? '');
    expect(hint?.textContent).toBe(
      '8文字以上で、大文字・小文字・数字・記号のうち3種類以上を使ってください。',
    );
    for (const input of [next(), repeated()]) {
      expect(input.minLength).toBe(8);
      expect(input.maxLength, 'nothing is cut off').toBe(-1);
      expect(input.getAttribute('passwordrules')).toMatch(/^minlength: 8; required: lower;/);
    }
    expect(current().hasAttribute('passwordrules')).toBe(false);
  });

  it('says that the present password is wrong, and goes on', async () => {
    const { fill, user } = await openForm();
    await fill(['wrong', 'Another-password', 'Another-password']);
    await waitFor(() => expect(alert()).toBe('現在のパスワードが違います。'));
    await waitFor(() => expect(document.activeElement).toBe(current()));
    expect(current().getAttribute('aria-invalid')).toBe('true');
    // Selected, so that the next attempt replaces it. The other two are still there.
    await user.keyboard('secret{Enter}');
    await heading('アカウント');
  });

  it.each([
    [() => failure(429, 'too_many_attempts', { 'Retry-After': '61' }), /2分後に/, false, false],
    [() => failure(400, 'password_too_long'), /長すぎます/, false, true],
    [() => failure(400, 'password_too_simple'), /3種類以上/, false, true],
    [() => failure(400, 'password_invalid_characters'), /使えない文字/, false, true],
    [() => failure(503, 'unavailable'), /混み合っています/, true, false],
    [() => Promise.reject(new TypeError('Failed to fetch')), /接続できません/, true, false],
  ])('explains other failures', async (answer, text, isInDoubt, isAboutNext) => {
    const { fill } = await openForm();
    server.overrides.set(CHANGE, answer);
    await fill(['secret', 'Another-password', 'Another-password']);
    await waitFor(() => expect(alert()).toMatch(text));
    // It may have worked although there is no answer.
    expect(/新しいパスワードでログイン/.test(alert() ?? '')).toBe(isInDoubt);
    expect(next().value).toBe('Another-password');
    expect(next().getAttribute('aria-invalid')).toBe(String(isAboutNext));
    expect(document.activeElement === next()).toBe(isAboutNext);
    const button = screen.getByRole<HTMLButtonElement>('button', { name: '変更する' });
    expect(button.disabled).toBe(false);
  });

  it('is sent once, however often the button is pressed', async () => {
    const answer = later();
    server.overrides.set(CHANGE, answer.wait);
    const { fill } = await openForm();
    await fill(['secret', 'Another-password', 'Another-password']);
    const button = screen.getByRole<HTMLButtonElement>('button', { name: '変更しています…' });
    expect(button.disabled).toBe(true);
    await act(async () => button.form?.requestSubmit());
    expect(server.count(CHANGE)).toBe(1);
    // Nor does it look as if it had worked.
    expect(button.isConnected && button.disabled).toBe(true);
    answer.answer(json(passwordSetOf(accountOf('alice'))));
    await heading('アカウント');
  });

  it('leads to the login if the session has ended meanwhile, and back', async () => {
    const { fill, user, path } = await openForm();
    server.user = null;
    await fill(['secret', 'Another-password', 'Another-password']);
    await heading('ログイン');
    await user.type(field('ユーザー名'), 'alice');
    await user.type(field('パスワード'), 'secret{Enter}');
    await heading('パスワードの変更');
    expect(path()).toBe('/account/password');
  });

  it('is refused while another one is on its way, and says so', async () => {
    const answer = later();
    server.overrides.set(CHANGE, answer.wait);
    const { fill, user } = await openForm();
    await fill(['secret', 'First-password', 'First-password']);
    await user.click(within(screen.getByRole('main')).getByRole('link', { name: 'アカウント' }));
    await heading('アカウント');
    await user.click(screen.getByRole('link', { name: /^パスワード/ }));
    await heading('パスワードの変更');
    await fill(['secret', 'Second-password', 'Second-password']);
    await waitFor(() => expect(alert()).toMatch(/今回の内容は送っていません/));
    expect(server.count(CHANGE)).toBe(1);
    expect(screen.queryByText(/パスワードを変更しました/)).toBeNull();
    answer.answer(json(passwordSetOf(accountOf('alice'))));
    await screen.findByText(/パスワードを変更しました/);
  });

  it('is finished before a logout, which is said on both screens', async () => {
    const answer = later();
    server.overrides.set(CHANGE, answer.wait);
    const { fill, user, path } = await openForm();
    await fill(['secret', 'Another-password', 'Another-password']);
    await user.click(screen.getByRole('link', { name: 'アカウント（alice）' }));
    await user.click(await screen.findByRole('button', { name: 'この端末からログアウト' }));
    expect(screen.getByRole('status').textContent).toMatch(/終わりしだい、ログアウトします/);
    answer.answer(json(passwordSetOf(accountOf('alice'))));
    await heading('ログイン');
    expect(path()).toBe('/login');
    expect(screen.getByText(/パスワードを変更して、ログアウトしました/)).toBeDefined();
    expect(server.user).toBeNull();
  });

  it('says that another tab was faster', async () => {
    server.overrides.set(CHANGE, () => failure(401, 'unauthenticated'));
    const { fill } = await openForm();
    await fill(['secret', 'Another-password', 'Another-password']);
    await waitFor(() => expect(alert()).toMatch(/別のタブで/));
    await waitFor(() => expect(document.activeElement).toBe(current()));
    expect(screen.queryByText(/もう一度ログイン/)).toBeNull();
  });

  it('does not disturb another tab', async () => {
    openApp('/sites/1');
    await heading('自宅');
    const other = new SessionStore();
    const stop = other.start();
    await waitFor(() => expect(other.getState().kind).toBe('in'));
    await act(() => other.changePassword('secret', 'Another-password'));
    await waitFor(() => expect(server.count('GET /api/v1/account')).toBeGreaterThan(2));
    expect(screen.getByRole('heading', { level: 1, name: '自宅' })).toBeDefined();
    stop();
  });
});
