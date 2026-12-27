import { useEffect, useEffectEvent } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { returnPath } from '../session/returnTo';
import type { Order, Question } from '../worker/messages';

/**
 * Screens that only show something, or save each change at once. On all others, something may have been typed, or issued
 * and not been copied yet.
 */
const ONLY_SHOWS =
  /^\/(sites\/\d+(\/(history|notices)(\/.*)?)?|account(\/notifications)?|licenses)?$/;

/** Whether the screen can be left without losing anything. */
function mayLeave(pathname: string): boolean {
  if (document.querySelector('dialog[open]')) return false;
  if (pathname !== '/login') return ONLY_SHOWS.test(pathname);
  return [...document.querySelectorAll<HTMLInputElement>('input:not([type="checkbox"])')].every(
    (input) => input.value === '',
  );
}

/**
 * Shows the page of a notification that was pressed, if the service worker finds this window (`worker/push.ts`). If
 * something could be lost here, it opens another one.
 */
export function useWorkerOrders(): void {
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  const hear = useEffectEvent(({ data, ports }: MessageEvent<Question | Order | undefined>) => {
    if (data?.kind === 'may_open') {
      const isHere = data.path === pathname + search;
      ports[0]?.postMessage(isHere || mayLeave(pathname));
    } else if (data?.kind === 'open' && data.path !== pathname + search) {
      navigate(returnPath({ returnTo: data.path }));
    }
  });
  useEffect(() => {
    if (!('serviceWorker' in navigator)) return;
    const { serviceWorker } = navigator;
    const listener = (event: MessageEvent) => hear(event);
    serviceWorker.addEventListener('message', listener);
    return () => serviceWorker.removeEventListener('message', listener);
  }, []);
}
