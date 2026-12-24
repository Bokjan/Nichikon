import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { createApi, type PasswordSet, take } from '../api/client';
import { ApiError } from '../api/errors';
import { messageFor, withdrawnText } from '../api/messages';
import { useSessionState, useStore } from '../session/context';
import ui from '../ui/ui.module.css';
import { Card } from './Card';
import styles from './Form.module.css';
import { Message, Waiting } from './Message';
import { PasswordForm } from './PasswordForm';
import { useLinkToken } from './useLinkToken';

/**
 * Sets a new password with a link from the administrator.
 *
 * When the page is loaded again, the link has to be opened again, which works for as long as it has not been
 * used.
 */
export function ResetPage() {
  const token = useLinkToken();
  return <ResetLink key={token} token={token} />;
}

type LinkState =
  | { readonly kind: 'asking' | 'invalid' }
  | { readonly kind: 'failed'; readonly error: unknown }
  | { readonly kind: 'valid'; readonly username: string }
  | { readonly kind: 'done'; readonly username: string; readonly set: PasswordSet };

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
            text="すでに使われたか、期限が切れたか、無効になっています。パスワードを設定済みの場合は、そのパスワードでログインしてください。まだの場合は、受け取ったリンクをもう一度開くか、管理者に新しいリンクを頼んでください。"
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
            doubt="設定できたか確認できませんでした。もう一度お試しください。"
            save={async (next) => {
              try {
                const set = await store.resetPassword(token, next);
                setLink({ kind: 'done', username: link.username, set });
              } catch (error) {
                if (!isInvalid(error)) throw error;
                setLink({ kind: 'invalid' });
              }
            }}
          />
          {/* In a window without the buttons of a browser, there is no other way. */}
          <Link to="/" className={styles.leave}>
            設定せずに最初の画面へ
          </Link>
        </Card>
      );
    case 'done':
      return (
        <Card key="done" title="パスワードを設定しました">
          <p>
            {link.username}&nbsp;としてログインしました。ほかの端末からはログアウトしました。
            {withdrawnText(link.set)}
          </p>
          <Link to="/" replace className={`${ui.action} ${ui.primary} ${styles.submit}`}>
            最初の画面へ
          </Link>
          <p>
            前のパスワードをほかの人に知られたおそれがある場合は、「アカウント」から、共有している相手とコレクターの認証情報も確認してください。
          </p>
          <Link to="/account" replace className={styles.leave}>
            「アカウント」を開く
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
