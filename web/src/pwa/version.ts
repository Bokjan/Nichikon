import { useSyncExternalStore } from 'react';

/** `crates/server/src/api/mod.rs` */
const HEADER = 'Nichikon-Page-Version';

const listeners = new Set<() => void>();
/** Which build of the pages the server has, as far as this page has heard. */
let present: string | null = null;

/** Written into the page by the build. `pnpm dev` has none. */
const own = () => document.querySelector<HTMLMetaElement>('meta[name="version"]')?.content;

/** To be called for each answer of the API. A server that does not deliver the pages itself says nothing. */
export function hearVersion({ headers }: Response): void {
  const version = headers.get(HEADER);
  if (version === null || version === present) return;
  present = version;
  for (const listener of listeners) listener();
}

/** Whether the server has other pages than this one, because it has been updated since. */
export function isOutdated(): boolean {
  const version = own();
  return version !== undefined && present !== null && version !== present;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export const useIsOutdated = () => useSyncExternalStore(subscribe, isOutdated);
