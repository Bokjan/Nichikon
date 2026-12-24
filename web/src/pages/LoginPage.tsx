import { type FormEvent, useRef, useState } from 'react';
import { Navigate, useLocation } from 'react-router';
import { ApiError } from '../api/errors';
import { messageFor } from '../api/messages';
import { useSessionState, useStore } from '../session/context';
import { returnPath } from '../session/returnTo';
import type { NewPassword } from '../session/store';
import { Card } from './Card';
import styles from './Form.module.css';
import { passwordField, ShowPasswords } from './ShowPasswords';

export function LoginPage() {
  const state = useSessionState();
  const location = useLocation();
  if (state.kind === 'in') return <Navigate to={returnPath(location.state)} replace />;
  return (
    <Card title="ログイン">
      {state.kind === 'out' && state.reason === 'ended' && (
        <p>ログインの状態が終了しました。もう一度ログインしてください。</p>
      )}
      {state.kind === 'out' && state.newPassword && <p>{NEW_PASSWORD[state.newPassword]}</p>}
      <LoginForm />
    </Card>
  );
}

/** For whoever logged out before there was an answer. */
const NEW_PASSWORD: Record<NewPassword, string> = {
  changed:
    'パスワードを変更して、ログアウトしました。次からは新しいパスワードでログインしてください。',
  uncertain:
    'ログアウトしました。パスワードが変更されたかどうかは確認できていません。新しいパスワードでログインできなければ、前のパスワードをお試しください。',
};

function LoginForm() {
  const store = useStore();
  const password = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<unknown>(null);
  const [isPending, setPending] = useState(false);
  const [isShown, setShown] = useState(false);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    // A second Enter can come before the button is disabled.
    if (isPending) return;
    const form = new FormData(event.currentTarget);
    setPending(true);
    setError(null);
    try {
      await store.login(String(form.get('username')), String(form.get('password')));
    } catch (error) {
      setError(error);
      if (error instanceof ApiError && error.code === 'invalid_credentials') {
        // Ready for the next attempt, which replaces the wrong one.
        password.current?.focus();
        password.current?.select();
      }
    } finally {
      setPending(false);
    }
  };

  return (
    // The method only matters if the script fails: the password must not get into the address.
    <form className={styles.form} method="post" onSubmit={submit}>
      <label className={styles.field}>
        ユーザー名
        <input
          name="username"
          type="text"
          autoComplete="username"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          required
        />
      </label>
      <label className={styles.field}>
        パスワード
        <input
          ref={password}
          name="password"
          autoComplete="current-password"
          {...passwordField(isShown)}
        />
      </label>
      <ShowPasswords isShown={isShown} onChange={setShown} />
      <div>
        {/* Always there, because screen readers only notice changes inside of it. */}
        <div role="alert" className={styles.error}>
          {error !== null && <p>{messageFor(error)}</p>}
        </div>
        <button type="submit" className={styles.submit} disabled={isPending}>
          {isPending ? 'ログインしています…' : 'ログイン'}
        </button>
      </div>
    </form>
  );
}
