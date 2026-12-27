import type { Scale } from './axis';
import type { BarSeries, Color, Series, Steps } from './option';
import { lengthOf, type Span } from './span';

/** How far the bars of a series can go. One with a higher value is cut off there. */
export function limitOf({ side }: BarSeries, { min = 0, max }: Scale): number {
  return side === 'down' ? -min : max;
}

/** Bars at one place, or lines, that are too high for the scale, and so are cut off at its edge. */
export interface Cut {
  /** The place on the axis to which the values belong. */
  readonly at: number;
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
        ...{ at: index + 0.5, side },
        from: before?.from ?? index + from,
        to: index + to,
        values: [...(before?.values ?? []), { color, value, ...(isPale && { isPale }) }],
      });
    });
  });
  return [...cuts.values()].sort((a, b) => a.at - b.at);
}

/** The values that count for the scale. Without the others, the places of all of them stay the same. */
export function withoutSpikes(
  values: readonly (number | null)[],
  spikes: readonly Steps[],
): readonly (number | null)[] {
  if (spikes.length === 0) return values;
  return values.map((value, index) =>
    spikes.some(({ from, to }) => from <= index && index < to) ? null : value,
  );
}

/** Nearer to each other than this share of what is visible, two of them have one sign, which is about as wide. */
const CLOSE = 1 / 40;

interface Lines {
  readonly series: readonly Series[];
  readonly scale: Scale;
  readonly view: Span;
  readonly stepMinutes: number;
  readonly offset: number;
}

/** How far a line from a high value to the one beside it goes on above the edge, from 0 to 1. */
function beyond(high: number | null = null, beside: number | null = null, edge: number): number {
  if (high === null || beside === null) return 0;
  // While a finger moves, what is beside it can be higher as well.
  return beside > edge ? 1 : (high - edge) / (high - beside);
}

/** Where lines are cut off within the visible part of the axis. Only spikes are, since all others fit the scale. */
export function cutLines({ series, scale, view, stepMinutes, offset }: Lines): Cut[] {
  const high = series.flatMap(({ values, spikes = [], stepMinutes: own, color, isPale }) => {
    const minuteOf = (step: number) =>
      own === undefined ? offset + step * stepMinutes : step * own;
    return spikes.flatMap(({ from, to }) => {
      const steps = Array.from({ length: to - from }, (_, index) => from + index).filter(
        (step) => (values[step] ?? 0) > scale.max,
      );
      const [first, last] = [steps[0], steps.at(-1)];
      if (first === undefined || last === undefined) return [];
      const [start, end] = [
        minuteOf(first - beyond(values[first], values[first - 1], scale.max)),
        minuteOf(last + beyond(values[last], values[last + 1], scale.max)),
      ];
      if (end < view.from || start > view.to) return [];
      const value = Math.max(...steps.map((step) => values[step] ?? 0));
      return [
        {
          ...{ from: Math.max(start, view.from), to: Math.min(end, view.to) },
          one: { color, value, ...(isPale && { isPale }) },
        },
      ];
    });
  });
  const groups: (typeof high)[] = [];
  for (const spike of high.sort((a, b) => a.from - b.from)) {
    const last = groups.at(-1);
    const end = Math.max(...(last ?? []).map(({ to }) => to));
    if (last && spike.from - end < CLOSE * lengthOf(view)) last.push(spike);
    else groups.push([spike]);
  }
  return groups.map((group) => {
    const [from, to] = [
      Math.min(...group.map(({ from }) => from)),
      Math.max(...group.map(({ to }) => to)),
    ];
    // The highest one of a line is enough. There is only one of each period, and that of the other one comes last.
    const values = [false, true].flatMap((pale) => {
      const own = group.map(({ one }) => one).filter(({ isPale = false }) => isPale === pale);
      return own.sort((a, b) => b.value - a.value).slice(0, 1);
    });
    return { side: 'up', at: (from + to) / 2, from, to, values };
  });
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
