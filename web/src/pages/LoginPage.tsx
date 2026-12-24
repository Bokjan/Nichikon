import { Navigate, useLocation } from 'react-router';
import { useSessionState } from '../session/context';
import { returnPath } from '../session/returnTo';
import type { NewPassword } from '../session/store';
import { Card } from './Card';
import { LoginForm } from './LoginForm';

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
