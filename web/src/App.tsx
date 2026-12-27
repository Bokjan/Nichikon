import { QueryClientProvider } from '@tanstack/react-query';
import { lazy, Suspense, useEffect } from 'react';
import { Navigate, Outlet, Route, Routes, useLocation, useMatch } from 'react-router';
import { Layout } from './layout/Layout';
import { INVITATION_PAGE, RESET_PAGE } from './links';
import { keepDevice } from './notifications/device';
import { useWorkerOrders } from './notifications/useWorkerOrders';
import { AccountPage } from './pages/AccountPage';
import { AdminPage } from './pages/AdminPage';
import { ErrorBoundary } from './pages/ErrorBoundary';
import { HomePage } from './pages/HomePage';
import { InvitationPage } from './pages/InvitationPage';
import { LicencesPage } from './pages/LicencesPage';
import { LoginPage } from './pages/LoginPage';
import { Waiting } from './pages/Message';
import { NewHomePage } from './pages/NewHomePage';
import { NotFoundPage } from './pages/NotFoundPage';
import { NoticesPage } from './pages/NoticesPage';
import { NotificationsPage } from './pages/NotificationsPage';
import { PasswordPage } from './pages/PasswordPage';
import { ResetPage } from './pages/ResetPage';
import { SessionNotice } from './pages/SessionNotice';
import { SettingsPage } from './pages/SettingsPage';
import { SetupPage } from './pages/SetupPage';
import { SitePage } from './pages/SitePage';
import { SessionContext, StoreContext, useSessionState } from './session/context';
import { loginState } from './session/returnTo';
import type { SessionStore } from './session/store';

/** On its own, so that the program does not start later for a screen that is not needed at first. */
const HistoryPage = lazy(async () => ({
  default: (await import('./pages/HistoryPage')).HistoryPage,
}));

const ReportPage = lazy(async () => ({
  default: (await import('./pages/ReportPage')).ReportPage,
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
  const state = useSessionState();
  const session = state.kind === 'in' ? state.session : null;
  // At each start, after each login, and now and then while the app stays open.
  useEffect(() => (session ? keepDevice(session) : undefined), [session]);
  useWorkerOrders();
  // Works without a login. It also has to come before the answer to who is logged in, because it removes
  // the secret in the link from the address.
  const isReset = useMatch(RESET_PAGE) !== null;
  // Likewise. It needs to know who is logged in, but takes care of that itself.
  const isInvitation = useMatch(INVITATION_PAGE) !== null;
  if (isReset) return <ResetPage />;
  if (isInvitation) return <InvitationPage />;
  if (state.kind !== 'in' && state.kind !== 'out') return <SessionNotice state={state} />;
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
          <Route
            path="/sites/:id/history/report/:period"
            element={
              <Suspense fallback={<Waiting />}>
                <ReportPage />
              </Suspense>
            }
          />
          <Route path="/sites/:id/notices" element={<NoticesPage />} />
          <Route path="/sites/:id/settings/:section?" element={<SettingsPage />} />
          <Route path="/sites/:id/settings/setup" element={<SetupPage />} />
          <Route path="/account/new-home" element={<NewHomePage />} />
          <Route path="/account" element={<AccountPage />} />
          <Route path="/account/password" element={<PasswordPage />} />
          <Route path="/account/notifications" element={<NotificationsPage />} />
          <Route path="/admin/:section?" element={<AdminPage />} />
          <Route path="/licenses" element={<LicencesPage />} />
          <Route path="*" element={<NotFoundPage />} />
        </Route>
      </Route>
    </Routes>
  );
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
