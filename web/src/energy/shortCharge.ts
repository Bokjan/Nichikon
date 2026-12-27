import type { Power } from '../api/client';
import type { Steps } from '../charts/option';
import { isAveraged } from './power';

/** A charge that takes more minutes than this is one that somebody wants to see. */
const LONGEST = 5;
/**
 * So much more than the panels generate has to go into the battery, and so much has to be bought. With clouds, the
 * values of a minute can differ by some 100 W, since they are read one after the other. With less than this, a
 * first or a last minute of which only a few seconds are charged stays, and is too low to change the scale much.
 */
const CLEARLY_W = 300;

/**
 * When the battery was charged from the grid for a few minutes only. The device cannot be told to do so for less than
 * a minute each day, and this is so much higher than all the rest that its charts would show nothing else.
 *
 * Only the values tell it, and not the hour or the mode. What is bought for a kettle does not go into the battery. A
 * charge that has just begun counts until it is longer: most of them end, and the scale would go up and down again.
 */
export function shortCharges(power: Power): Steps[] {
  // Within 15 minutes, a short one is no higher than the rest.
  if (isAveraged(power)) return [];
  const { battery_power_w, pv_power_w, grid_power_w } = power;
  const isFromGrid = (index: number) => {
    const [battery, solar, grid] = [battery_power_w, pv_power_w, grid_power_w].map(
      (values) => values[index] ?? null,
    ) as [number | null, number | null, number | null];
    if (battery === null || solar === null || grid === null) return false;
    return battery - Math.max(solar, 0) >= CLEARLY_W && -grid >= CLEARLY_W;
  };
  const charges: Steps[] = [];
  let from: number | null = null;
  // The step after the last one ends what still goes on.
  for (let index = 0; index <= battery_power_w.length; index++) {
    if (isFromGrid(index)) from ??= index;
    else if (from !== null) {
      if (index - from <= LONGEST) charges.push({ from, to: index });
      from = null;
    }
  }
  return charges;
}
