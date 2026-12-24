import { createContext, use, useEffect, useState, useSyncExternalStore } from 'react';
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
 * Whether the user has just changed the password. Stays the same for as long as the screen is shown that
 * asks for it, and is over after that.
 */
export function useHasNewPassword(): boolean {
  const session = useSession();
  const [hasNewPassword] = useState(session.hasNewPassword);
  useEffect(() => {
    session.hasNewPassword = false;
  }, [session]);
  return hasNewPassword;
}

/** The session of the logged-in user. Only for what is shown after the login. */
export function useSession(): Session {
  const session = use(SessionContext);
  if (!session) throw new Error('nobody is logged in');
  return session;
}
