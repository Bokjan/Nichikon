import { useEffect, useRef, useState } from 'react';
import { isSame, type Period } from './period';
import type { PeriodData } from './usePeriod';

/** What the charts show: curves of the power, or bars of the energy. */
export type Quantity = 'power' | 'energy';

/**
 * How long the screen may stay as it is after another period has been chosen. Most answers come
 * earlier, so that everything changes at once, and only once.
 */
export const HOLD_MS = 200;

/**
 * What is shown of a period while the next one is on its way: that one as soon as it is there, and until then, for
 * a moment, the one before, with the title that belongs to it.
 */
export function useHeld<T extends { readonly period: Period; readonly isSettled: boolean }>(
  data: T,
): T {
  const [held, setHeld] = useState(data);
  const latest = useRef(data);
  useEffect(() => {
    latest.current = data;
  }, [data]);

  const isReady = data.isSettled || isSame(data.period, held.period);
  if (isReady && held !== data) setHeld(data);
  useEffect(() => {
    if (isReady) return;
    const timer = setTimeout(() => setHeld(latest.current), HOLD_MS);
    return () => clearTimeout(timer);
  }, [isReady]);
  return isReady ? data : held;
}

/**
 * What to show of the period that has been chosen, `data`: everything at once when it is there. Until
 * then, for a moment, the screen stays as it is, with the title that belongs to it. If it takes
 * longer, it changes to the new period without its numbers: old ones must never be under a new date.
 *
 * `picture` is then the last period of the same kind of which there was something to draw. Its curves or bars
 * stay, faintly and without anything to read, so that the screen does not become empty and full again.
 */
export function useShown(
  data: PeriodData,
  quantity: Quantity,
): { shown: PeriodData; picture: PeriodData | null } {
  const shown = useHeld(data);
  const [picture, setPicture] = useState<PeriodData | null>(null);
  const drawnOf = ({ power, items }: PeriodData) =>
    quantity === 'power' && power ? power.value : items.value;
  const drawn = drawnOf(shown);
  if (drawn !== null && (picture === null || drawnOf(picture) !== drawn)) setPicture(shown);
  const isOfKind = picture !== null && picture.period.kind === shown.period.kind;
  return { shown, picture: drawn === null && isOfKind ? picture : null };
}
