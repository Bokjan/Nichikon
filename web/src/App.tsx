import { QueryClientProvider } from '@tanstack/react-query';
import { lazy, Suspense, useEffect } from 'react';
import { Navigate, Outlet, Route, Routes, useLocation, useMatch } from 'react-router';
import { messageFor } from './api/messages';
import { Layout } from './layout/Layout';
import { AccountPage } from './pages/AccountPage';
import { ErrorBoundary } from './pages/ErrorBoundary';
import { HomePage } from './pages/HomePage';
import { LoginPage } from './pages/LoginPage';
import { Message, Waiting } from './pages/Message';
import { NewHomePage } from './pages/NewHomePage';
import { NotFoundPage } from './pages/NotFoundPage';
import { PasswordPage } from './pages/PasswordPage';
import { ResetPage } from './pages/ResetPage';
import { SettingsPage } from './pages/SettingsPage';
import { SetupPage } from './pages/SetupPage';
import { SitePage } from './pages/SitePage';
import { SessionContext, StoreContext, useSessionState, useStore } from './session/context';
import { loginState } from './session/returnTo';
import type { SessionStore } from './session/store';

/** On its own, so that the program does not start later for a screen that is not needed at first. */
const HistoryPage = lazy(async () => ({
  default: (await import('./pages/HistoryPage')).HistoryPage,
}));

/** Has to be inside of a router. */
export function App({ store }: { store: SessionStore }) {
  useEffect(() => store.start(), [store]);
  return (
    <StoreContext value={store}>
      <ErrorBoundary>
        <Screens />
      </ErrorBoundary>
    </StoreContext>
  );
}

/** As long as it is not known who is logged in, no address leads anywhere. */
function Screens() {
  const store = useStore();
  const state = useSessionState();
  // Works without a login. It also has to come before the answer to who is logged in, because it removes
  // the secret in the link from the address. `crates/server/src/resets.rs` has the same path.
  const isReset = useMatch('/password-reset') !== null;
  if (isReset) return <ResetPage />;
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
    case 'in':
    case 'out':
      return (
        <Routes>
          <Route path="/login" element={<LoginPage />} />
          <Route element={<LoggedIn />}>
            <Route element={<Layout />}>
              <Route index element={<HomePage />} />
              <Route path="/sites/:id" element={<SitePage />} />
              <Route
                path="/sites/:id/history/:kind?/:date?"
                element={
                  <Suspense fallback={<Waiting />}>
                    <HistoryPage />
                  </Suspense>
                }
              />
              <Route path="/sites/:id/settings" element={<SettingsPage />} />
              <Route path="/sites/:id/settings/setup" element={<SetupPage />} />
              <Route path="/account/new-home" element={<NewHomePage />} />
              <Route path="/account" element={<AccountPage />} />
              <Route path="/account/password" element={<PasswordPage />} />
              <Route path="*" element={<NotFoundPage />} />
            </Route>
          </Route>
        </Routes>
      );
  }
}

/** Everything inside belongs to the session. Without one, it leads to the login. */
function LoggedIn() {
  const state = useSessionState();
  const location = useLocation();
  if (state.kind !== 'in') {
    // After a logout, the next user has no use for the address of the last one.
    const isLogout = state.kind === 'out' && state.reason === 'logged_out';
    return <Navigate to="/login" replace state={isLogout ? null : loginState(location)} />;
  }
  const { session } = state;
  return (
    // With a key, the screens of one user are not reused for another.
    <SessionContext key={session.id} value={session}>
      <QueryClientProvider client={session.queries}>
        <Outlet />
      </QueryClientProvider>
    </SessionContext>
  );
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
