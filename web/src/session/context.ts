import { createContext, use, useSyncExternalStore } from 'react';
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

/** The session of the logged-in user. Only for what is shown after the login. */
export function useSession(): Session {
  const session = use(SessionContext);
  if (!session) throw new Error('nobody is logged in');
  return session;
}
