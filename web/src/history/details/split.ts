import type { EnergyItem } from '../../api/client';
import { selfConsumption, selfSufficiency } from '../../energy/shares';
import { formatEnergy } from '../../format';

/** A part of an amount of energy. */
export interface Part {
  /** In kWh as it is shown, so that the parts add up to the amount. */
  readonly amount: string;
  /** In percent as it is shown. Both together are 100. */
  readonly percent: number;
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
  const own = Math.round(share);
  return {
    total,
    parts: {
      own: {
        amount: Math.max(Number(total) - Number(gridAmount), 0).toFixed(1),
        percent: own,
      },
      grid: { amount: gridAmount, percent: 100 - own },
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
