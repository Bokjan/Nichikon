import { useMemo } from 'react';
import { useLook } from './look';

/** What has steps of colour in tokens.css. */
export type Shaded = 'solar' | 'grid' | 'house';

/** Those of one hue, from nothing to a lot, as they are now: in the dark, others are used, but not on paper. */
export function useShades(place: Shaded): readonly string[] {
  const { isDark, isPaper } = useLook();
  // biome-ignore lint/correctness/useExhaustiveDependencies: the style sheet has others in the dark
  return useMemo(() => {
    const style = getComputedStyle(document.documentElement);
    return style.getPropertyValue(`--${place}-shades`).trim().split(/\s+/);
  }, [place, isDark, isPaper]);
}

export interface Edges {
  /** Where each cell begins, and where the last one ends. In whole pixels, or there would be seams. */
  readonly at: readonly number[];
  /** Between two cells. Only where they are large enough for that. */
  readonly gap: number;
}

/** In pixels of the style sheets. */
const [ROOM_FOR_GAP, GAP] = [5, 1];

/** Divides some pixels of the screen among cells. `scale` is how many of them are in one of the style sheets. */
export function edgesOf(length: number, count: number, scale: number): Edges {
  return {
    at: Array.from({ length: count + 1 }, (_, index) => Math.round((length * index) / count)),
    gap: length / count / scale >= ROOM_FOR_GAP ? Math.round(GAP * scale) : 0,
  };
}
