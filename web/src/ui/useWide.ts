import { useSyncExternalStore } from 'react';

/** Where the menu is at the side, as in the style sheets. */
const WIDE = '(min-width: 60em)';

function subscribe(onChange: () => void): () => void {
  const query = matchMedia(WIDE);
  query.addEventListener('change', onChange);
  return () => query.removeEventListener('change', onChange);
}

let wasWide = false;

/** As it was before the page is printed: paper is narrow, but what was open on the screen belongs on it. */
function readWide(): boolean {
  if (!matchMedia('print').matches) wasWide = matchMedia(WIDE).matches;
  return wasWide;
}

/** Whether there is room for everything, so that nothing is folded. */
export const useWide = () => useSyncExternalStore(subscribe, readWide);
