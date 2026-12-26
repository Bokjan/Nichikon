import { type RefObject, useEffect, useState } from 'react';

/** So far below or above what is visible, something is fetched before one sees it. */
const MARGIN = '400px 0px';

/** Whether an element is on the screen, or nearly. */
export function useNear(element: RefObject<HTMLElement | null>): boolean {
  const [isNear, setNear] = useState(false);
  useEffect(() => {
    if (!element.current) return;
    const observer = new IntersectionObserver(
      // If several came at once, the last one is how it is now.
      (entries) => setNear(entries.at(-1)?.isIntersecting === true),
      { rootMargin: MARGIN },
    );
    observer.observe(element.current);
    return () => observer.disconnect();
  }, [element]);
  return isNear;
}

/** Whether it has ever been there. */
export function useSeen(element: RefObject<HTMLElement | null>): boolean {
  const isNear = useNear(element);
  const [isSeen, setSeen] = useState(false);
  if (isNear && !isSeen) setSeen(true);
  return isSeen;
}
