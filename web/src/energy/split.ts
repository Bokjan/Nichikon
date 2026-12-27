import type { EnergyItem } from '../api/client';
import { formatEnergy, withUnit } from '../format';
import { JOINER } from '../noBreak';
import { selfConsumption, selfSufficiency } from './shares';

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
  if (percent > 0 && percent < 1) return withUnit(1, '%未満');
  if (percent > 99 && percent < 100) return withUnit(99, '%以上');
  return withUnit(Math.round(percent), '%');
}

/** 「99%以上」 as 99 and 「以上」, to write the words smaller, or the unit somewhere else. */
export function piecesOf(share: string): { number: string; limit: string } {
  const [number = '', limit = ''] = share.replace(JOINER, '').split('%');
  return { number, limit };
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
export interface Destinations extends Omit<Split, 'problem'> {
  /** What stayed at home, in its two parts. `null` if these cannot be told apart. */
  readonly kept: { readonly direct: Part; readonly charged: Part } | null;
  readonly problem: Split['problem'] | 'charge_unknown' | 'more_charged';
}

/**
 * Where the generated energy went: used directly, charged, or sold. It takes for granted that only this was
 * charged. The device does not count where the energy in the battery came from.
 */
export function destinationOf(energy: EnergyItem): Destinations {
  const { pv_wh, sold_wh, charged_wh } = energy;
  const both = split(pv_wh, sold_wh, selfConsumption(energy));
  if (both.parts === null || pv_wh === null || sold_wh === null) return { ...both, kept: null };
  if (charged_wh === null) return { ...both, kept: null, problem: 'charge_unknown' };
  // Some of it came from the grid, or the counter for charging has counted too much.
  if (charged_wh + sold_wh > pv_wh) return { ...both, kept: null, problem: 'more_charged' };
  return { ...both, kept: divided(both.parts.own, charged_wh, (charged_wh / pv_wh) * 100) };
}

/** Divides what stayed at home, so that both amounts and both shares add up to it as they are shown. */
function divided(own: Part, charged_wh: number, share: number): Destinations['kept'] {
  const charged = Math.min(Number(formatEnergy(charged_wh)), Number(own.amount));
  const direct = Number((Number(own.amount) - charged).toFixed(1));
  // An amount that is shown as nothing has no share either.
  const percent = charged === 0 ? 0 : direct === 0 ? own.percent : share;
  const rest = own.percent - percent;
  // Both are whole numbers, unless one is too small for that. Then the other one is rounded on its own.
  const isWhole = percent >= 1 && rest >= 1;
  const restShown = isWhole ? Math.round(own.percent) - Math.round(percent) : rest;
  return {
    direct: { amount: direct.toFixed(1), percent: rest, share: shareText(restShown) },
    charged: { amount: charged.toFixed(1), percent, share: shareText(percent) },
  };
}

/** Where the used energy came from. */
export const sourceOf = (energy: EnergyItem): Split =>
  split(energy.house_wh, energy.bought_wh, selfSufficiency(energy));

/**
 * 「自給率」 and 「自家消費率」 as they are shown. Every screen has them from here, so that nothing is 「99%以上」 in one
 * place and 100% in another. `null` if they are not known, or if nothing was used or generated.
 */
export const sufficiencyIn = (energy: EnergyItem): Part | null =>
  sourceOf(energy).parts?.own ?? null;
export const consumptionIn = (energy: EnergyItem): Part | null =>
  destinationOf(energy).parts?.own ?? null;
