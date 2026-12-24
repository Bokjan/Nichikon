import { createContext, use, useEffect, useState, useSyncExternalStore } from 'react';
import type { PasswordSet } from '../api/client';
import type { Session } from './session';
import type { SessionState, SessionStore } from './store';

export const StoreContext = createContext<SessionStore | null>(null);
export const SessionContext = createContext<Session | null>(null);

export function useStore(): SessionStore {
  const store = use(StoreContext);
  if (!store) throw new Error('no session store');
  return store;
}

export function useSessionState(): SessionState {
  const store = useStore();
  return useSyncExternalStore(store.subscribe, store.getState);
}

/**
 * What has come of a new password, if the user has just changed it. Stays the same for as long as the screen
 * is shown that asks for it, and is over after that.
 */
export function useNewPassword(): PasswordSet | null {
  const session = useSession();
  const [newPassword] = useState(session.newPassword);
  useEffect(() => {
    session.newPassword = null;
  }, [session]);
  return newPassword;
}

/** The session of the logged-in user. Only for what is shown after the login. */
export function useSession(): Session {
  const session = use(SessionContext);
  if (!session) throw new Error('nobody is logged in');
  return session;
}
