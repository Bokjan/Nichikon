import { useCallback, useMemo, useState } from 'react';
import type { Side } from './axis';
import type { Key, PaleKey } from './parts';

/** Stands for all that is of another period, whatever its colour. */
export const PALE = 'pale';
export type KeyId = Key['place'] | typeof PALE;

/** What a chart says about its keys. Together, they tell which chart it is. */
interface Keyed {
  readonly keys: readonly Key[];
  readonly pale?: PaleKey;
  readonly unit: string;
}

const idsOf = ({ keys, pale }: Keyed): KeyId[] => {
  const places = keys.map(({ place }) => place);
  return pale ? [...places, PALE] : places;
};
const nameOf = ({ keys, unit }: Keyed) => [unit, ...keys.map(({ place }) => place)].join(' ');

/** Which keys of which charts are off, by the names of the charts. */
type Off = Readonly<Record<string, readonly KeyId[]>>;

export interface Switches {
  readonly off: Off;
  /** Switches a key of a chart off or on. The last one stays on. */
  readonly press: (chart: Keyed, id: KeyId) => void;
}

/**
 * What somebody has switched off in the legends of some charts. For whoever is there longer than these, which go
 * while something is loading. Nothing is kept beyond that.
 */
export function useSwitches(): Switches {
  const [off, setOff] = useState<Off>({});
  const press = useCallback(
    (chart: Keyed, id: KeyId) =>
      setOff((off) => {
        const [name, ids] = [nameOf(chart), idsOf(chart)];
        const now = offIn(chart, off[name]);
        const next = now.includes(id) ? now.filter((other) => other !== id) : [...now, id];
        if (next.length === ids.length) return off;
        // That of another period, which is not there at the moment, stays as it is.
        const others = (off[name] ?? []).filter((other) => !ids.includes(other));
        return { ...off, [name]: [...others, ...next] };
      }),
    [],
  );
  return useMemo(() => ({ off, press }), [off, press]);
}

/** Those keys of a chart that are off. None if nothing would be left, because the other period has gone. */
function offIn(chart: Keyed, off: readonly KeyId[] = []): readonly KeyId[] {
  const ids = idsOf(chart);
  const own = off.filter((id) => ids.includes(id));
  return own.length === ids.length ? [] : own;
}

/** The same object as long as nothing changes in this chart. */
export function useOff(chart: Keyed, switches: Switches | undefined): readonly KeyId[] {
  const off = switches?.off[nameOf(chart)];
  return useMemo(() => offIn(chart, off), [chart, off]);
}

/** What is to be drawn of a chart. */
export interface Visible {
  /** Whether each of its series is, in their order. */
  readonly has: readonly boolean[];
  /** The only direction of something that goes both ways, if the other one is off. */
  readonly side: Side | null;
}

/** What of a series tells to which key it belongs. */
interface Drawn {
  readonly color: string;
  readonly above?: string;
  readonly below?: string;
  readonly side?: Side;
  readonly isPale?: boolean;
}

export function visibleIn<T extends Drawn>(
  { keys, series }: { readonly keys: readonly Key[]; readonly series: readonly T[] },
  off: readonly KeyId[],
): Visible & { readonly series: readonly T[] } {
  if (off.length === 0) return { has: series.map(() => true), side: null, series };
  const on = keys.filter(({ place }) => !off.includes(place));
  // Without both, the other period alone is left, and that has both.
  const side = on.length < keys.length ? (on[0]?.side ?? null) : null;
  const has = series.map((one) => {
    if (one.isPale) {
      return !off.includes(PALE) && (side === null || !one.side || one.side === side);
    }
    // A single line for both directions. The scale leaves out one of them.
    if (one.above || one.below) return on.length > 0;
    return on.some(({ place }) => one.color === `--${place}`);
  });
  const left = series.filter((_, index) => has[index]);
  return { has, side, series: side === null ? left : left.map((one) => inColorOf(one, side)) };
}

/** A line for both directions in the colour of one, also along 0: that of the other would look as if it was there. */
function inColorOf<T extends Drawn>(one: T, side: Side): T {
  const { color, above = color, below = color } = one;
  if (above === below) return one;
  const own = side === 'up' ? above : below;
  return { ...one, color: own, above: own, below: own };
}
