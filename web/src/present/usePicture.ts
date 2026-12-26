import { useSyncExternalStore } from 'react';
import { PICTURES, type Picture, pictureOf } from './pictures';

/**
 * Kept in this browser and not with the account: a screen on the wall and a phone can have different ones. It says
 * nothing about anybody, so it also stays for the next user, and it is the same for all homes.
 */
const KEY = 'nichikon.picture';

/** What was chosen where nothing can be stored. It lasts as long as the page. */
let unstored: string | null = null;
const listeners = new Set<() => void>();

function read(): string | null {
  if (unstored !== null) return unstored;
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

function subscribe(onChange: () => void): () => void {
  listeners.add(onChange);
  // Of another tab.
  window.addEventListener('storage', onChange);
  return () => {
    listeners.delete(onChange);
    window.removeEventListener('storage', onChange);
  };
}

export function choosePicture({ id }: Picture): void {
  try {
    localStorage.setItem(KEY, id);
    unstored = null;
  } catch {
    // Forbidden or full.
    unstored = id;
  }
  for (const tell of listeners) tell();
}

/** The picture of the flows that was chosen in this browser. */
export const usePicture = (): Picture => pictureOf(useSyncExternalStore(subscribe, read));

/** Fetches what may be chosen next, so that it is there at once. If that fails, it is tried again when it is shown. */
export function loadPictures(): void {
  for (const { load } of PICTURES) load?.().catch(() => {});
}
