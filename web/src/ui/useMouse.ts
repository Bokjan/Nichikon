import { useSyncExternalStore } from 'react';

/** As in the style sheets. */
const MOUSE = '(hover: hover) and (pointer: fine)';

function subscribe(onChange: () => void): () => void {
  const query = matchMedia(MOUSE);
  query.addEventListener('change', onChange);
  return () => query.removeEventListener('change', onChange);
}

/** Whether there is a mouse, or something as exact, and not only a finger. */
export const useMouse = () => useSyncExternalStore(subscribe, () => matchMedia(MOUSE).matches);
