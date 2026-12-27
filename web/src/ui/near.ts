import { type RefObject, useEffect, useState } from 'react';

/** So far below or above what is visible, something is fetched before one sees it. */
const MARGIN = '400px 0px';

/** Whether an element is on the screen, or nearly. */
export function useNear(element: RefObject<HTMLElement | null>): boolean {
  const [isNear, setNear] = useState(false);
  useEffect(() => observe(element.current, setNear), [element]);
  return isNear;
}

/** Whether it has ever been there. Nobody looks any more after that. */
export function useSeen(element: RefObject<HTMLElement | null>): boolean {
  const [isSeen, setSeen] = useState(false);
  useEffect(() => {
    if (isSeen) return;
    return observe(element.current, (isNear) => {
      if (isNear) setSeen(true);
    });
  }, [element, isSeen]);
  return isSeen;
}

function observe(element: HTMLElement | null, tell: (isNear: boolean) => void) {
  if (!element) return;
  const observer = new IntersectionObserver(
    // If several came at once, the last one is how it is now.
    (entries) => tell(entries.at(-1)?.isIntersecting === true),
    { rootMargin: MARGIN },
  );
  observer.observe(element);
  return () => observer.disconnect();
}
