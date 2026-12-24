import type { Scale } from './axis';
import type { BarSeries, Color } from './option';

/** How far the bars of a series can go. One with a higher value is cut off there. */
export function limitOf({ side }: BarSeries, { min = 0, max }: Scale): number {
  return side === 'down' ? -min : max;
}

/** Bars at one place that are too high for the scale, and so are cut off at its edge. */
export interface Cut {
  readonly index: number;
  readonly side: 'up' | 'down';
  /** From where to where on the axis, for the sign that something is missing in between. */
  readonly from: number;
  readonly to: number;
  /** What they are in truth, in the order in which they are beside each other. */
  readonly values: readonly {
    readonly color: Color;
    readonly value: number;
    readonly isPale?: boolean;
  }[];
}

/** The part of a place that a series has: all of it, or beside each other, its share. */
export function partOf(series: readonly BarSeries[], index: number): { from: number; to: number } {
  // One that is pale lies behind the others, and has all of it as well.
  if (series[index]?.side || series.some(({ isPale }) => isPale)) return { from: 0, to: 1 };
  return { from: index / series.length, to: (index + 1) / series.length };
}

export function cutIn(series: readonly BarSeries[], scale: Scale): Cut[] {
  const cuts = new Map<string, Cut>();
  series.forEach((one, order) => {
    const { color, side = 'up', isPale } = one;
    const { from, to } = partOf(series, order);
    one.values.forEach((value, index) => {
      if (value === null || value <= limitOf(one, scale)) return;
      const before = cuts.get(`${side} ${index}`);
      cuts.set(`${side} ${index}`, {
        ...{ index, side },
        from: before?.from ?? index + from,
        to: index + to,
        values: [...(before?.values ?? []), { color, value, ...(isPale && { isPale }) }],
      });
    });
  });
  return [...cuts.values()].sort((a, b) => a.index - b.index);
}

/** Between two of them, in rem. */
const GAP = 0.375;

interface Label {
  /** The middle of what it belongs to. */
  readonly at: number;
  readonly width: number;
  /** Where there is not enough room for all, those with the highest ones stay. */
  readonly value: number;
}

/**
 * Where labels beside each other begin: in the middle of what they belong to, or as near to that as the
 * others and the ends allow. In the order of the axis, from `start` to `end`. `null` where there is no room.
 */
export function placed(labels: readonly Label[], start: number, end: number): (number | null)[] {
  const kept = new Set(labels);
  const needed = () => [...kept].reduce((sum, { width }) => sum + width + GAP, -GAP);
  while (kept.size > 0 && needed() > end - start) {
    kept.delete([...kept].reduce((least, label) => (label.value < least.value ? label : least)));
  }
  // What those from here on need.
  let rest = needed();
  let next = start;
  return labels.map((label) => {
    if (!kept.has(label)) return null;
    const left = Math.min(Math.max(label.at - label.width / 2, next), end - rest);
    rest -= label.width + GAP;
    next = left + label.width + GAP;
    return left;
  });
}
