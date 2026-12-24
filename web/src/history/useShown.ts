import { useEffect, useRef, useState } from 'react';
import type { Power } from '../api/client';
import { isSame } from './period';
import type { PeriodData } from './usePeriod';

/**
 * How long the screen may stay as it is after another period has been chosen. Most answers come
 * earlier, so that everything changes at once, and only once.
 */
export const HOLD_MS = 200;

/**
 * What to show of the period that has been chosen, `data`: everything at once when it is there. Until
 * then, for a moment, the screen stays as it is, with the title that belongs to it. If it takes
 * longer, it changes to the new period without its numbers: old ones must never be under a new date.
 *
 * `picture` are then the curves of the last period of the same kind. They stay, faintly and
 * without anything to read, so that the screen does not become empty and full again.
 */
export function useShown(data: PeriodData): { shown: PeriodData; picture: Power | null } {
  const [held, setHeld] = useState(data);
  const [picture, setPicture] = useState<{ kind: string; power: Power } | null>(null);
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

  const shown = isReady ? data : held;
  const power = shown.power.value;
  if (power && picture?.power !== power) setPicture({ kind: shown.period.kind, power });
  const isOfKind = picture !== null && picture.kind === shown.period.kind;
  return { shown, picture: power === null && isOfKind ? picture.power : null };
}
