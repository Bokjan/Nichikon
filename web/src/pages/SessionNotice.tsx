import { useEffect } from 'react';
import { messageFor } from '../api/messages';
import { useStore } from '../session/context';
import type { SessionState } from '../session/store';
import form from '../ui/Form.module.css';
import { Message, Waiting } from '../ui/Message';
import ui from '../ui/ui.module.css';
import { Card } from './Card';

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
                ? 'パスワードの設定が終わりしだい、ログアウトします…'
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
            text={`${messageFor(state.error)}このブラウザでは、まだログインしたままです。`}
            action={{ label: 'もう一度ログアウト', run: () => void store.logout() }}
            secondAction={{ label: '元の画面に戻る', run: () => void store.check(true) }}
          />
        </main>
      );
  }
}

/** After the last answer, which can take 15 seconds itself. */
const RECHECK_MS = 10_000;

/**
 * What there is of the program without a connection. No menu: it would need to know who is logged in and
 * which homes they see, and nothing of that is kept on the device.
 */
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
    <Card title="表示できません">
      <p>{messageFor(error)}つながると自動で表示します。</p>
      <button
        type="button"
        className={`${ui.action} ${ui.primary} ${form.submit}`}
        onClick={() => void store.check()}
      >
        もう一度試す
      </button>
    </Card>
  );
}
