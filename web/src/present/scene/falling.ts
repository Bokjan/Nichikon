/*
 * Rain and snow as a pattern that is repeated in both directions. It never changes, but looks as if there were no order.
 */

/** Of the pattern. */
export const WIDE = 220;

/** Light rain or snow has the first one, moderate the first two, and heavy all of them. */
export const LAYERS = [1, 2, 3] as const;
export type Layer = (typeof LAYERS)[number];

type What = 'rain' | 'snow';

/**
 * How high the pattern is, which is also how far it moves before it begins again. All layers of the rain take the same
 * time for it, so a higher one is faster. With a time of its own for each, the browser would have three times as often
 * something to do that is only bookkeeping.
 */
const HIGH = { rain: { 1: 220, 2: 260, 3: 320 }, snow: { 1: 260, 2: 260, 3: 260 } } as const;

export const highOf = (what: What, layer: Layer): number => HIGH[what][layer];

/** Lines of one width. Those without a length are dots. */
interface Strokes {
  readonly size: number;
  readonly at: readonly { readonly x: number; readonly y: number; readonly length: number }[];
}

/**
 * Steps across and down, in parts of the pattern. With each of them, a number is far from all before it. Every layer has
 * its own, or the same two lines would meet everywhere.
 */
const STEPS = {
  1: [0.7549, 0.5698],
  2: [0.618, 0.4142],
  3: [0.7321, 0.8393],
} as const;

/** Evenly, but not on lines that one would see. */
const spread = (count: number, layer: Layer, high: number) =>
  Array.from({ length: count }, (_, index) => {
    const [across, down] = STEPS[layer];
    const aside = Math.sin(index * 12.9898 + layer) * 0.04;
    return {
      x: ((index * across + aside + 1) % 1) * WIDE,
      y: ((index * down + 2 * aside + 1) % 1) * high,
    };
  });

const RAIN = {
  1: { count: 23, size: 1.3, length: 14 },
  2: { count: 30, size: 1.3, length: 18 },
  3: { count: 60, size: 1.5, length: 26 },
} as const;

const SNOW = {
  1: { count: 25, sizes: [5.4, 8.2] },
  2: { count: 28, sizes: [3.6, 5.4] },
  3: { count: 46, sizes: [3, 6.4] },
} as const;

/** What falls in one layer: lines of rain in one width, or flakes in two sizes. */
export function strokesOf(what: What, layer: Layer): readonly Strokes[] {
  const high = highOf(what, layer);
  if (what === 'rain') {
    const { count, size, length } = RAIN[layer];
    return [{ size, at: spread(count, layer, high).map((place) => ({ ...place, length })) }];
  }
  const { count, sizes } = SNOW[layer];
  const all = spread(count, layer, high).map((place) => ({ ...place, length: 0 }));
  return sizes.map((size, turn) => ({ size, at: all.filter((_, index) => index % 2 === turn) }));
}
