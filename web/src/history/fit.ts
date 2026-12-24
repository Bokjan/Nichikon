import type { Scale } from '../charts/axis';

/** Values in Wh that share an axis, and which of them have the energy of several places in one. */
export interface Weighed {
  readonly values: readonly (number | null)[];
  readonly isSummed: readonly boolean[];
  /** Whether the last one is not over. */
  readonly isOpen: boolean;
  readonly side?: 'up' | 'down';
}

/** Only what is so much higher than the scale would make all others too low to compare them. */
const CLEARLY = 1.5;

/**
 * The scale for bars of which some have the energy of a gap of several days. Those do not count if they are
 * clearly higher than all others, and are cut off then (see `charts/cut.ts`). Unless there are no others that
 * are over: today may have only begun, and one cannot measure anything by that.
 *
 * `scaleOf` gets the lists in the same order, without what does not count.
 */
export function fitting(
  lists: readonly Weighed[],
  scaleOf: (lists: readonly (readonly (number | null)[])[]) => Scale,
): Scale {
  const hasUsual = lists.some(({ values, isSummed, isOpen }) =>
    values.some(
      (value, index) =>
        value !== null && !isSummed[index] && !(isOpen && index === values.length - 1),
    ),
  );
  if (!hasUsual) return scaleOf(lists.map(({ values }) => values));
  const usual = scaleOf(
    lists.map(({ values, isSummed }) =>
      values.map((value, index) => (isSummed[index] ? null : value)),
    ),
  );
  // Only by that of the usual ones: if one that fits could make room for the next one, the last would be far
  // too high.
  return scaleOf(
    lists.map(({ values, isSummed, side }) => {
      const limit = (side === 'down' ? -(usual.min ?? 0) : usual.max) * CLEARLY;
      return values.map((value, index) =>
        value !== null && isSummed[index] && value / 1000 > limit ? null : value,
      );
    }),
  );
}
