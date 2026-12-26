import { useSyncExternalStore } from 'react';

/**
 * How something is shown, as it was chosen in this browser. It is not kept with the account, because a screen on the
 * wall and a phone can have different ones. Nothing personal may be in it: it stays for the next user.
 */
export interface StoredChoice {
  /** `null` as long as nothing has been chosen. It can also be something of another version. */
  readonly read: () => string | null;
  readonly choose: (value: string) => void;
  readonly subscribe: (onChange: () => void) => () => void;
}

export function storedChoice(key: string): StoredChoice {
  /** What was chosen where nothing can be stored. It lasts as long as the page. */
  let unstored: string | null = null;
  const listeners = new Set<() => void>();
  return {
    read: () => {
      if (unstored !== null) return unstored;
      try {
        return localStorage.getItem(key);
      } catch {
        return null;
      }
    },
    choose: (value) => {
      try {
        localStorage.setItem(key, value);
        unstored = null;
      } catch {
        // Forbidden or full.
        unstored = value;
      }
      for (const tell of listeners) tell();
    },
    subscribe: (onChange) => {
      listeners.add(onChange);
      // Of another tab.
      window.addEventListener('storage', onChange);
      return () => {
        listeners.delete(onChange);
        window.removeEventListener('storage', onChange);
      };
    },
  };
}

/** There from the first moment, so that nothing on the screen has to change after it has been painted. */
export const useStored = ({ subscribe, read }: StoredChoice) =>
  useSyncExternalStore(subscribe, read);
