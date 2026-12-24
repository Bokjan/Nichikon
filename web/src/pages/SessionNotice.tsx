import { useEffect } from 'react';
import { messageFor } from '../api/messages';
import { useStore } from '../session/context';
import type { SessionState } from '../session/store';
import { Message, Waiting } from './Message';

/** What is shown as long as it is not certain who is logged in. */
export function SessionNotice({
  state,
}: {
  state: Exclude<SessionState, { kind: 'in' } | { kind: 'out' }>;
}) {
  const store = useStore();
  switch (state.kind) {
    case 'checking':
      return (
        <main>
          <Waiting />
        </main>
      );
    case 'unreachable':
      return <Unreachable error={state.error} />;
    case 'leaving':
      return (
        <main>
          <Waiting
            text={
              state.isWaiting
                ? 'パスワードの設定が終わるのを待って、ログアウトします…'
                : 'ログアウトしています…'
            }
          />
        </main>
      );
    case 'logout_failed':
      return (
        <main>
          <Message
            title="ログアウトできませんでした"
            text={`${messageFor(state.error)}このブラウザは、まだログインしたままです。`}
            action={{ label: 'もう一度ログアウト', run: () => void store.logout() }}
            secondAction={{ label: '元の画面に戻る', run: () => void store.check(true) }}
          />
        </main>
      );
  }
}

/** After the last answer, which can take 15 seconds itself. */
const RECHECK_MS = 10_000;

function Unreachable({ error }: { error: unknown }) {
  const store = useStore();
  // Each failure is an error of its own, and starts the time again.
  // biome-ignore lint/correctness/useExhaustiveDependencies: see above
  useEffect(() => {
    const check = () => void store.check();
    const timer = setTimeout(check, RECHECK_MS);
    window.addEventListener('online', check);
    return () => {
      clearTimeout(timer);
      window.removeEventListener('online', check);
    };
  }, [store, error]);
  return (
    <main>
      <Message
        title="表示できません"
        text={`${messageFor(error)}つながると自動で表示します。`}
        action={{ label: 'もう一度試す', run: () => void store.check() }}
      />
    </main>
  );
}
