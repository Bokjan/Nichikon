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
  let kept = lists.map(({ values, isSummed }) =>
    values.map((value, index) => (isSummed[index] ? null : value)),
  );
  for (;;) {
    const scale = scaleOf(kept);
    // One that fits after all can make room for the next one.
    const next = lists.map(({ values, side }, list) => {
      const limit = (side === 'down' ? -(scale.min ?? 0) : scale.max) * CLEARLY;
      return values.map((value, index) =>
        value !== null && value / 1000 <= limit ? value : (kept[list]?.[index] ?? null),
      );
    });
    const count = (some: readonly (readonly (number | null)[])[]) =>
      some.flat().filter((value) => value !== null).length;
    if (count(next) === count(kept)) return scale;
    kept = next;
  }
}
