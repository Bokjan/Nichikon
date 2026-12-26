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
    <Card title="ログイン" about="発電と蓄電池の様子を見るアプリ">
      {state.kind === 'out' && state.reason === 'ended' && (
        <p>ログアウトされました。もう一度ログインしてください。</p>
      )}
      {state.kind === 'out' && state.newPassword && <p>{NEW_PASSWORD[state.newPassword]}</p>}
      <LoginForm />
    </Card>
  );
}

/** For whoever logged out before there was an answer. */
const NEW_PASSWORD: Record<NewPassword, string> = {
  changed:
    'パスワードを変更して、ログアウトしました。次回からは新しいパスワードでログインしてください。',
  uncertain:
    'ログアウトしました。パスワードが変更されたかどうかは、確認できませんでした。新しいパスワードでログインできない場合は、前のパスワードをお試しください。',
};
