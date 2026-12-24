import type { EnergyItem } from '../../api/client';
import { selfConsumption, selfSufficiency } from '../../energy/shares';
import { formatEnergy, withUnit } from '../../format';
import { SPACE } from '../../noBreak';

/** A part of an amount of energy. */
export interface Part {
  /** In kWh as it is shown, so that the parts add up to the amount. */
  readonly amount: string;
  /** In percent. */
  readonly percent: number;
  /** The same as it is shown. */
  readonly share: string;
}

/** A share in percent. What is there must not look like nothing, and what lacks something not like all. */
export function shareText(percent: number): string {
  if (percent > 0 && percent < 1) return `${withUnit(1, '%')}${SPACE}未満`;
  if (percent > 99 && percent < 100) return `${withUnit(99, '%')}${SPACE}以上`;
  return withUnit(Math.round(percent), '%');
}

export interface Split {
  /** The whole amount in kWh, as shown. */
  readonly total: string;
  /** What stayed at home or came from there, and what the grid took or gave. `null` if that cannot be told. */
  readonly parts: { readonly own: Part; readonly grid: Part } | null;
  /** Why it cannot, or what is unusual. */
  readonly problem: 'unknown' | 'nothing' | 'more_sold' | 'more_bought' | null;
}

/**
 * Divides an amount by the share that stayed at home, in percent. Only what the counters say: where the energy in
 * the battery came from is not among that.
 */
function split(whole: number | null, grid: number | null, share: number | null): Split {
  const total = formatEnergy(whole);
  if (whole === null || grid === null) return { total, parts: null, problem: 'unknown' };
  if (Number(total) === 0) return { total, parts: null, problem: 'nothing' };
  if (share === null) return { total, parts: null, problem: 'more_sold' };
  const gridAmount = formatEnergy(grid);
  const ownAmount = Math.max(Number(total) - Number(gridAmount), 0).toFixed(1);
  // An amount that is shown as nothing has no share either.
  const percent = Number(gridAmount) === 0 ? 100 : Number(ownAmount) === 0 ? 0 : share;
  const own = shareText(percent);
  // Both together are 100, also if both are rounded up.
  const rest = percent >= 1 && percent <= 99 ? 100 - Math.round(percent) : 100 - percent;
  return {
    total,
    parts: {
      own: { amount: ownAmount, percent, share: own },
      grid: { amount: gridAmount, percent: 100 - percent, share: shareText(rest) },
    },
    problem: grid > whole ? 'more_bought' : null,
  };
}

/** Where the generated energy went. */
export const destinationOf = (energy: EnergyItem): Split =>
  split(energy.pv_wh, energy.sold_wh, selfConsumption(energy));

/** Where the used energy came from. */
export const sourceOf = (energy: EnergyItem): Split =>
  split(energy.house_wh, energy.bought_wh, selfSufficiency(energy));
