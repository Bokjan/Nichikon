import { type RefObject, useState } from 'react';
import type { Span } from './span';

interface Options {
  /** What the axis stands for. The position ends with it, since the next one has other values there. */
  key?: string;
  /** What has the focus while somebody reads the values. */
  surface: RefObject<HTMLElement | null>;
  /** The visible part of the axis. What its unit is, is up to the charts. */
  view: Span;
  /** How long a step is, and when the first one begins if that is not at the start of the axis. */
  step: number;
  offset?: number;
  /** When the first and the last step begin that can be selected. */
  first: number;
  last: number;
  /** What is said before anything is selected, if that is not the last one. */
  usual?: number;
  /** Whether a step stands for all of its length, as an average or a bar does, and not only for its start. */
  isSpan: boolean;
}

interface State {
  readonly key: string;
  /**
   * What is selected. Not as the number of a step, so that it stays the same when the steps become longer or
   * shorter.
   */
  readonly at: number | null;
  /**
   * What a screen reader says stays the same as long as the user does nothing. Otherwise, it would read out
   * the last values again and again, since new ones come every minute.
   */
  readonly spoken: number | null;
}

const nowhere = (key: string): State => ({ key, at: null, spoken: null });

const clamp = (value: number, least: number, most: number) =>
  Math.min(Math.max(value, least), most);

/** The one position at which the values of all charts with the same axis are read. */
export function usePosition(options: Options) {
  const { key = '', surface, view, step, offset = 0, first, last, isSpan } = options;
  const { usual = last } = options;
  const [state, setState] = useState<State>(() => nowhere(key));
  // React draws again with it before anything is shown.
  if (state.key !== key) setState(nowhere(key));
  const { at, spoken } = state;

  const stepAt = (at: number) => {
    const index = (at - offset) / step;
    return isSpan ? Math.floor(index) : Math.round(index);
  };
  const startOf = (index: number) => offset + index * step;
  // The steps that begin before the end of what is visible, and those of them with values, which may be
  // none. One that begins just at the end is the first one of what comes next.
  const seen = {
    first: (isSpan ? Math.floor : Math.ceil)((view.from - offset) / step),
    last: Math.ceil((view.to - offset) / step) - 1,
  };
  const low = Math.max(stepAt(first), seen.first);
  const high = Math.min(stepAt(last), seen.last);
  const isEmpty = low > high;
  const said = isEmpty
    ? clamp(stepAt(spoken ?? usual), seen.first, seen.last)
    : clamp(stepAt(spoken ?? usual), low, high);
  return {
    /** The step that is selected, `null` if there is none. */
    selected: at === null || isEmpty ? null : clamp(stepAt(at), low, high),
    /** The one that a screen reader speaks of, also if none is selected. */
    said,
    startOf,
    /** Where the step begins that is the nearest one to a place on the axis and has values. */
    nearest: (at: number) => startOf(stepAt(clamp(at, first, last))),
    select: (at: number) => setState({ key, at, spoken: at }),
    leave: () => {
      const isFocused = surface.current === document.activeElement;
      setState((state) => ({ ...state, at: null, spoken: isFocused ? state.spoken : null }));
    },
    /** From now on, what is said stays the same. */
    hold: () => setState((state) => ({ ...state, spoken: startOf(said) })),
  };
}

export type Position = ReturnType<typeof usePosition>;
