import { type RefObject, useEffect, useState, useSyncExternalStore } from 'react';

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

/** Whether an element has ever been on the screen, or nearly: what it needs is then fetched before one sees it. */
export function useSeen(element: RefObject<HTMLElement | null>): boolean {
  const [isSeen, setSeen] = useState(false);
  useEffect(() => {
    if (isSeen || !element.current) return;
    const observer = new IntersectionObserver(
      (entries) => entries.some(({ isIntersecting }) => isIntersecting) && setSeen(true),
      { rootMargin: '400px 0px' },
    );
    observer.observe(element.current);
    return () => observer.disconnect();
  }, [isSeen, element]);
  return isSeen;
}
