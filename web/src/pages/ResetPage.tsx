import { useEffect, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router';
import { createApi, take } from '../api/client';
import { ApiError } from '../api/errors';
import { messageFor } from '../api/messages';
import { useSessionState, useStore } from '../session/context';
import { Card } from './Card';
import styles from './Form.module.css';
import { Message, Waiting } from './Message';
import { PasswordForm } from './PasswordForm';

/**
 * Sets a new password with a link from the administrator.
 *
 * What follows the `#` in the link is as good as a password. It is taken out of the address at once,
 * whatever else has to be waited for, and kept nowhere but here. When the page is loaded again, the link
 * has to be opened again, which works for as long as it has not been used.
 */
export function ResetPage() {
  const { hash, pathname } = useLocation();
  const navigate = useNavigate();
  const [token, setToken] = useState(hash.slice(1));
  // Not a layout effect: when the page is loaded, the router does not listen yet at that moment.
  useEffect(() => {
    // Also if another link is opened in the same tab, which does not load the page again.
    if (hash === '') return;
    setToken(hash.slice(1));
    navigate(pathname, { replace: true });
  }, [hash, pathname, navigate]);
  return <ResetLink key={token} token={token} />;
}

type LinkState =
  | { readonly kind: 'asking' | 'invalid' }
  | { readonly kind: 'failed'; readonly error: unknown }
  | { readonly kind: 'valid' | 'done'; readonly username: string };

const isInvalid = (error: unknown) => error instanceof ApiError && error.code === 'invalid_link';

function ResetLink({ token }: { token: string }) {
  const store = useStore();
  const [attempt, setAttempt] = useState(0);
  const [link, setLink] = useState<LinkState>({ kind: token ? 'asking' : 'invalid' });

  // biome-ignore lint/correctness/useExhaustiveDependencies: another attempt asks again
  useEffect(() => {
    if (!token) return;
    const controller = new AbortController();
    const { signal } = controller;
    take(createApi({ signal }).POST('/api/v1/password-resets/lookup', { body: { token } })).then(
      ({ username }) => setLink({ kind: 'valid', username }),
      (error) => {
        if (signal.aborted) return;
        setLink(isInvalid(error) ? { kind: 'invalid' } : { kind: 'failed', error });
      },
    );
    return () => controller.abort();
  }, [token, attempt]);

  switch (link.kind) {
    case 'asking':
      return (
        <main>
          <Waiting />
        </main>
      );
    case 'failed':
      return (
        <main>
          <Message
            title="リンクを確認できません"
            text={messageFor(link.error)}
            action={{
              label: 'もう一度試す',
              run: () => {
                setLink({ kind: 'asking' });
                setAttempt(attempt + 1);
              },
            }}
          />
        </main>
      );
    case 'invalid':
      return (
        <main>
          <Message
            title="このリンクは使えません"
            text="すでに使われたか、期限が切れたか、新しいリンクに替わっています。パスワードを設定した後なら、そのパスワードでログインしてください。まだなら、受け取ったリンクをもう一度開くか、管理者に新しいリンクを頼んでください。"
            action={{ label: '最初の画面へ', run: '/' }}
          />
        </main>
      );
    case 'valid':
      return (
        <Card key="form" title="新しいパスワードの設定">
          <OtherUser username={link.username} />
          <PasswordForm
            username={link.username}
            labels={['設定してログイン', '設定しています…']}
            doubt="設定できたかどうかは分かりません。もう一度お試しください。"
            save={async (next) => {
              try {
                await store.resetPassword(token, next);
                setLink({ kind: 'done', username: link.username });
              } catch (error) {
                if (!isInvalid(error)) throw error;
                setLink({ kind: 'invalid' });
              }
            }}
          />
        </Card>
      );
    case 'done':
      return (
        <Card key="done" title="パスワードを設定しました">
          <p>{link.username}&nbsp;としてログインしました。他の端末はログアウトしました。</p>
          <Link to="/" replace className={styles.submit}>
            画面を開く
          </Link>
        </Card>
      );
  }
}

/** The link may be opened where somebody else in the family is logged in. */
function OtherUser({ username }: { username: string }) {
  const state = useSessionState();
  if (state.kind !== 'in' || state.session.account.username === username) return null;
  return (
    <p>
      このブラウザでは {state.session.account.username}&nbsp;がログインしています。設定すると、
      {username}
      &nbsp;に切り替わります。
    </p>
  );
}
