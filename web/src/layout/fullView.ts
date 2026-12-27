import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useSyncExternalStore,
} from 'react';
import { useLocation, useMatch, useNavigate } from 'react-router';
import { useVisible } from '../live/useVisible';
import { STAY } from '../ui/Heading';
import { useWide } from '../ui/useWide';

/** In the address, so that it survives when the page is loaded again after an update of the server. */
const [NAME, VALUE] = ['view', 'full'];

export interface FullView {
  /** 「現在」 is shown without the menu, on a display that stays awake. */
  readonly isFull: boolean;
  /** The browser has given all of the screen to it. It never does that by itself, as after a reload. */
  readonly isFullscreen: boolean;
  /** Has to be called while a button is pressed, or the browser refuses all of the screen. */
  readonly open: () => void;
  readonly close: () => void;
}

const FullViewContext = createContext<FullView>({
  isFull: false,
  isFullscreen: false,
  open: () => {},
  close: () => {},
});
export const FullViewProvider = FullViewContext.Provider;
export const useFullView = () => useContext(FullViewContext);

function subscribe(onChange: () => void): () => void {
  document.addEventListener('fullscreenchange', onChange);
  return () => document.removeEventListener('fullscreenchange', onChange);
}

const isFullscreenNow = () => Boolean(document.fullscreenElement);

/** Belongs to the frame around the screens, so that it goes on when another home is chosen. */
export function useFullViewOfLayout(): FullView {
  const { search, pathname } = useLocation();
  const navigate = useNavigate();
  const isPresent = useMatch('/sites/:id') !== null;
  const isWide = useWide();
  const isFull = isPresent && isWide && new URLSearchParams(search).get(NAME) === VALUE;
  const isFullscreen = useSyncExternalStore(subscribe, isFullscreenNow);
  useAwake(isFull);

  const show = useCallback(
    (search: string) => void navigate({ pathname, search }, { replace: true, state: STAY }),
    [navigate, pathname],
  );
  // Not with what follows from the screen, or it would no longer be listening when that changes.
  const close = useCallback(() => show(''), [show]);
  useEffect(() => {
    if (!isFull) return;
    // Escape in a browser that has given all of the screen ends that, and never arrives as a key.
    const follow = () => {
      if (!isFullscreenNow()) close();
    };
    const press = (event: KeyboardEvent) => {
      // It has closed something else, or is about to.
      const isTaken = event.defaultPrevented || document.querySelector('dialog[open]') !== null;
      if (event.key === 'Escape' && !isTaken) close();
    };
    document.addEventListener('fullscreenchange', follow);
    window.addEventListener('keydown', press);
    return () => {
      document.removeEventListener('fullscreenchange', follow);
      window.removeEventListener('keydown', press);
    };
  }, [isFull, close]);

  useEffect(() => {
    if (!isFull) return;
    // However it is left: with a button, or to another screen.
    return leaveFullscreen;
  }, [isFull]);

  return useMemo(
    () => ({
      ...{ isFull, isFullscreen, close },
      open: () => {
        enterFullscreen();
        if (!isFull) show(`?${NAME}=${VALUE}`);
      },
    }),
    [isFull, isFullscreen, close, show],
  );
}

/** Where a browser cannot or does not want to, the menu is still gone. */
function enterFullscreen(): void {
  document.documentElement.requestFullscreen?.({ navigationUI: 'hide' }).catch(() => {});
}

function leaveFullscreen(): void {
  if (isFullscreenNow()) document.exitFullscreen().catch(() => {});
}

/** Keeps the display from going dark, where the browser can do that. */
function useAwake(isWanted: boolean): void {
  // The browser lets go of it when the page is hidden, and does not take it up again.
  const isVisible = useVisible();
  useEffect(() => {
    if (!isWanted || !isVisible || !('wakeLock' in navigator)) return;
    let isOver = false;
    let lock: WakeLockSentinel | null = null;
    const release = () => void lock?.release().catch(() => {});
    navigator.wakeLock.request('screen').then(
      (granted) => {
        lock = granted;
        if (isOver) release();
      },
      // With an empty battery, for example. Nothing else depends on it.
      () => {},
    );
    return () => {
      isOver = true;
      release();
    };
  }, [isWanted, isVisible]);
}
