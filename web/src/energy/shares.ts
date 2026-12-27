import type { EnergyItem } from '../api/client';

/**
 * What can be calculated from the energy of a period. Only here: the server does not do it, and every
 * screen has to come to the same result. The shares of several days are those of their sums, and not
 * the average of the shares of each day. How they are shown is decided in `split.ts`.
 */

/**
 * 自給率: the part of the consumption that was not bought, in percent. `null` if it is unknown or if
 * nothing was used.
 */
export function selfSufficiency({
  house_wh,
  bought_wh,
}: Pick<EnergyItem, 'house_wh' | 'bought_wh'>): number | null {
  if (house_wh === null || bought_wh === null || house_wh <= 0) return null;
  // More is bought than used if the battery is charged from the grid.
  return Math.max((house_wh - bought_wh) / house_wh, 0) * 100;
}

/**
 * 自家消費率: the part of the generation that was not sold, in percent. `null` if it is unknown or if
 * nothing was generated.
 */
export function selfConsumption({
  pv_wh,
  sold_wh,
}: Pick<EnergyItem, 'pv_wh' | 'sold_wh'>): number | null {
  if (pv_wh === null || sold_wh === null || pv_wh <= 0) return null;
  // Then something else than the sun was sold as well, and the share has no meaning. It is not 0.
  if (sold_wh > pv_wh) return null;
  return ((pv_wh - sold_wh) / pv_wh) * 100;
}
