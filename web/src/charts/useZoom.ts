import { type RefObject, useCallback, useMemo, useRef, useState } from 'react';
import { isSame, type Span } from './span';

/** Which part of a period is visible. `null` stands for all of it. */
export interface Zoom {
  /** Of which period. */
  readonly key: string;
  readonly span: Span | null;
  /** Where it was before a movement that is still going on, and otherwise the same. */
  readonly settled: Span | null;
  readonly isMoving: boolean;
  /** Whether it has ever been something else than all of it. */
  readonly hasChanged: boolean;
  /** As a part of a movement, which `settle` has to end. */
  readonly move: (span: Span | null) => void;
  readonly settle: (span: Span | null) => void;
  /** The charts, for whatever has the focus and disappears with the zoom. */
  readonly charts: RefObject<HTMLDivElement | null>;
}

type State = Pick<Zoom, 'key' | 'span' | 'settled' | 'isMoving' | 'hasChanged'>;

const wholeOf = (key: string): State => ({
  key,
  span: null,
  settled: null,
  isMoving: false,
  hasChanged: false,
});

/**
 * The visible part of the charts. It ends with the period that `key` stands for, and nothing else than
 * the user changes it: new values may come, and time goes on.
 */
export function useZoom(key: string): Zoom {
  const [state, setState] = useState(() => wholeOf(key));
  // React draws again with it before anything is shown.
  if (state.key !== key) setState(wholeOf(key));
  // A gesture that began in another period changes nothing in this one.
  const move = useCallback(
    (span: Span | null) =>
      setState((state) => {
        // At an end of the axis, or with the shortest span, nothing changes however far one goes.
        if (state.key !== key || isSame(state.span, span)) return state;
        return { ...state, span, isMoving: true };
      }),
    [key],
  );
  const settle = useCallback(
    (span: Span | null) =>
      setState((state) => {
        if (state.key !== key) return state;
        if (!state.isMoving && isSame(state.settled, span)) return state;
        const hasChanged = state.hasChanged || span !== null;
        return { key, span, settled: span, isMoving: false, hasChanged };
      }),
    [key],
  );
  const charts = useRef<HTMLDivElement>(null);
  return useMemo(() => ({ ...state, move, settle, charts }), [state, move, settle]);
}
