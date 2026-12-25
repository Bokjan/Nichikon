import { useSyncExternalStore } from 'react';

/** Only Chrome and its relatives have it, so it is missing in the types. */
interface InstallEvent extends Event {
  prompt(): Promise<unknown>;
}

/** How this browser can put the program on the home screen: when asked by a button, or only by hand. */
export type InstallWay = 'button' | 'ios';

const KEY = 'nichikon.installHint';

const listeners = new Set<() => void>();
let offer: InstallEvent | null = null;
let isInstalled = false;
/** Also for browsers that do not let anything be stored. */
let isDismissed = false;

function announce(): void {
  for (const listener of listeners) listener();
}

/** The browser offers it only once and early, long before somebody comes to the screen that shows it. */
export function watchInstall(): () => void {
  const keep = (event: Event) => {
    // Otherwise Chrome shows a hint of its own on phones.
    event.preventDefault();
    offer = event as InstallEvent;
    announce();
  };
  const finish = () => {
    offer = null;
    isInstalled = true;
    announce();
  };
  window.addEventListener('beforeinstallprompt', keep);
  window.addEventListener('appinstalled', finish);
  return () => {
    window.removeEventListener('beforeinstallprompt', keep);
    window.removeEventListener('appinstalled', finish);
    offer = null;
    isInstalled = false;
    isDismissed = false;
  };
}

/** Has the browser ask the user. An offer can be used once, and Chrome makes another one later. */
export async function install(): Promise<void> {
  const used = offer;
  offer = null;
  await used?.prompt();
  announce();
}

export function dismissInstall(): void {
  isDismissed = true;
  try {
    localStorage.setItem(KEY, 'dismissed');
  } catch {
    // Then it comes back with the next start.
  }
  announce();
}

/** Whether it has been started from the home screen, and has a window without an address bar. */
export function isStandalone(): boolean {
  return (
    window.matchMedia?.('(display-mode: standalone)').matches === true ||
    // iOS before 15.4 has only this.
    ('standalone' in navigator && navigator.standalone === true)
  );
}

function installWay(): InstallWay | null {
  // Without HTTPS it would only be a bookmark, that does not start without a connection.
  if (!window.isSecureContext || isInstalled || wasDismissed() || isStandalone()) return null;
  if (offer) return 'button';
  return isIos() ? 'ios' : null;
}

function wasDismissed(): boolean {
  try {
    return isDismissed || localStorage.getItem(KEY) !== null;
  } catch {
    return isDismissed;
  }
}

/** An iPad says that it is a Mac, but no Mac has a touch screen. */
export const isIos = () =>
  /iPhone|iPad|iPod/.test(navigator.userAgent) ||
  (navigator.userAgent.includes('Macintosh') && navigator.maxTouchPoints > 1);

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** `null` if there is nothing to say, because it is installed, cannot be, or nobody wants to hear of it. */
export const useInstallWay = () => useSyncExternalStore(subscribe, installWay);
