import { useSyncExternalStore } from 'react';

/** `crates/server/src/api/mod.rs` */
const HEADER = 'Nichikon-Page-Version';

const listeners = new Set<() => void>();
/** Which build of the pages the server has, as far as this page has heard. */
let present: string | null = null;
/** How often the server itself has answered, and not a proxy in its place. */
let answers = 0;

/** Written into the page by the build. `pnpm dev` has none. */
export const ownVersion = () =>
  document.querySelector<HTMLMetaElement>('meta[name="version"]')?.content;

/** To be called for each answer of the API. A server that does not deliver the pages itself says nothing. */
export function hearVersion({ headers }: Response): void {
  const version = headers.get(HEADER);
  if (version === null) return;
  answers++;
  if (version === present) return;
  present = version;
  for (const listener of listeners) listener();
}

/** Grows with each answer of the server. */
export const countAnswers = () => answers;

/** The build that the server has instead of this one, because it has been updated. `null` if it has not. */
function newVersion(): string | null {
  const version = ownVersion();
  return version === undefined || version === present ? null : present;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export const useNewVersion = () => useSyncExternalStore(subscribe, newVersion);
