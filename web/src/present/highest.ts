import { useState } from 'react';
import type { Power, Reading } from '../api/client';
import { highestOf } from '../energy/power';
import { isWithin } from '../energy/today';
import { usedPower } from '../format';

/** The highest power of a day so far, in W. `null` if there is none yet. */
export interface Highest {
  /** Of which day, by its start. */
  readonly day: string | null;
  readonly solar: number | null;
  readonly house: number | null;
}

const NOTHING: Highest = { day: null, solar: null, house: null };

/**
 * That of the curves, or of the present reading if that is higher: the minute in which it is comes with the curves
 * up to a minute later, and until then nobody should see less beside it. It is kept for so long, and to the end of
 * the day.
 */
export function higher(before: Highest, power: Power | null, reading: Reading | null): Highest {
  if (!power) return before;
  const known = before.day === power.start ? before : NOTHING;
  const now = reading && isWithin(power, Date.parse(reading.ts)) ? reading : null;
  const next = {
    day: power.start,
    solar: highestOf([known.solar, highestOf(power.pv_power_max_w), now?.pv_power_w ?? null]),
    house: highestOf([
      known.house,
      highestOf(power.house_power_max_w),
      usedPower(now?.house_power_w ?? null),
    ]),
  };
  const isSame = (['day', 'solar', 'house'] as const).every((key) => next[key] === before[key]);
  return isSame ? before : next;
}

/** The highest power of today, for as long as somebody looks. */
export function useHighest(power: Power | null, reading: Reading | null): Highest {
  const [held, setHeld] = useState(NOTHING);
  const highest = higher(held, power, reading);
  // React draws again with it before anything is shown.
  if (highest !== held) setHeld(highest);
  return power ? highest : NOTHING;
}
