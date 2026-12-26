import type { ComponentType } from 'react';
import type { PictureProps } from './pictures';

type Show = ComponentType<PictureProps>;

export interface CodeState {
  /** `null` as long as it is not there. */
  readonly Show: Show | null;
  /** The last attempt to fetch it was in vain. This stays while there is another one. */
  readonly hasFailed: boolean;
}

/**
 * The code of a picture. Not `lazy()`, which would never try again after a failure: a screen on the wall would be
 * without the picture until somebody loads the page again.
 */
export interface Code {
  readonly read: () => CodeState;
  /** Fetches it, unless it is there or on its way. Can be called as often as one likes. */
  readonly load: () => void;
  readonly subscribe: (onChange: () => void) => () => void;
}

const MISSING: CodeState = { Show: null, hasFailed: false };
const FAILED: CodeState = { Show: null, hasFailed: true };

/** Of a picture that is part of the app. */
export function presentCode(Show: Show): Code {
  const state = { Show, hasFailed: false };
  return { read: () => state, load: () => {}, subscribe: () => () => {} };
}

/** Of one that is fetched when it is needed. */
export function laterCode(fetch: () => Promise<{ default: Show }>): Code {
  let state = MISSING;
  let isLoading = false;
  const listeners = new Set<() => void>();
  const become = (next: CodeState) => {
    isLoading = false;
    state = next;
    for (const tell of listeners) tell();
  };
  return {
    read: () => state,
    load: () => {
      if (state.Show || isLoading) return;
      isLoading = true;
      fetch().then(
        ({ default: Show }) => become({ Show, hasFailed: false }),
        () => become(FAILED),
      );
    },
    subscribe: (onChange) => {
      listeners.add(onChange);
      return () => listeners.delete(onChange);
    },
  };
}
