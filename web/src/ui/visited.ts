import { createContext, useContext, useState } from 'react';
import { useLocation } from 'react-router';

/** The address that was shown before the present one, or `null` if this is the first. */
const BeforeContext = createContext<string | null>(null);
export const BeforeProvider = BeforeContext.Provider;
export const useBefore = () => useContext(BeforeContext);

/** Follows the address, for whoever provides it to the screens. */
export function useVisited(): string | null {
  const { pathname } = useLocation();
  const [visited, setVisited] = useState<{ now: string; before: string | null }>({
    now: pathname,
    before: null,
  });
  if (visited.now === pathname) return visited.before;
  setVisited({ now: pathname, before: visited.now });
  return visited.now;
}

/** State of a navigation into a detail. It says where the way back leads without a new step in the history. */
export const from = (pathname: string) => ({ from: pathname });
