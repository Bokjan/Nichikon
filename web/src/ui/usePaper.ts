import { useSyncExternalStore } from 'react';

const PAPER = 'print';

/** Between these two events, which come before the pages are counted and when all is over. */
let isPrinting = false;

function subscribe(onChange: () => void): () => void {
  const begin = () => {
    isPrinting = true;
    onChange();
  };
  const end = () => {
    isPrinting = false;
    onChange();
  };
  const query = matchMedia(PAPER);
  window.addEventListener('beforeprint', begin);
  window.addEventListener('afterprint', end);
  query.addEventListener('change', onChange);
  return () => {
    window.removeEventListener('beforeprint', begin);
    window.removeEventListener('afterprint', end);
    query.removeEventListener('change', onChange);
  };
}

const read = () => isPrinting || matchMedia(PAPER).matches;

/**
 * Whether the page is just being printed. For what changes its height by that: the media query alone comes too late,
 * and the last page would be missing.
 */
export const usePaper = () => useSyncExternalStore(subscribe, read);
