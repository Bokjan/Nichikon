import type { EnergyItem } from '../api/client';
import type { Key } from '../charts/parts';

/** The amounts of energy of some time, whether that is an item of the server or several of them added up. */
export type Energy = Pick<
  EnergyItem,
  'pv_wh' | 'house_wh' | 'bought_wh' | 'sold_wh' | 'charged_wh' | 'discharged_wh'
>;

/** The amounts of energy, in the order in which totals, tables and values show them. */
export const AMOUNTS = [
  { place: 'solar', name: '発電', of: (item) => item.pv_wh },
  { place: 'house', name: '消費', of: (item) => item.house_wh },
  { place: 'grid', name: '買電', of: (item) => item.bought_wh },
  { place: 'sold', name: '売電', of: (item) => item.sold_wh },
  { place: 'battery', name: '充電', of: (item) => item.charged_wh },
  { place: 'discharged', name: '放電', of: (item) => item.discharged_wh },
] as const satisfies readonly (Key & { of: (item: Energy) => number | null })[];

/** Whether any amount is known. Without one, there is nothing to say about the energy. */
export const hasEnergy = (energy: Energy) => AMOUNTS.some(({ of }) => of(energy) !== null);
