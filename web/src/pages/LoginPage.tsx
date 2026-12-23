import { type FormEvent, useRef, useState } from 'react';
import { Navigate, useLocation } from 'react-router';
import { ApiError } from '../api/errors';
import { messageFor } from '../api/messages';
import { useSessionState, useStore } from '../session/context';
import { returnPath } from '../session/returnTo';
import { Heading } from './Heading';
import styles from './LoginPage.module.css';

export function LoginPage() {
  const state = useSessionState();
  const location = useLocation();
  if (state.kind === 'in') return <Navigate to={returnPath(location.state)} replace />;
  return (
    <main className={styles.page}>
      <div className={styles.card}>
        <p className={styles.brand}>
          <img src="/icon.svg" alt="" width="40" height="40" />
          Nichikon
        </p>
        <Heading title="ログイン" className={styles.title} />
        {state.kind === 'out' && state.reason === 'ended' && (
          <p>ログインの状態が終了しました。もう一度ログインしてください。</p>
        )}
        <LoginForm />
      </div>
    </main>
  );
}

function LoginForm() {
  const store = useStore();
  const password = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<unknown>(null);
  const [isPending, setPending] = useState(false);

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
          type="password"
          autoComplete="current-password"
          required
        />
      </label>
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
