import { expect, it } from 'vitest';
import { energyOf } from '../test/server';
import { hasEnergy } from './columns';

const DAY = '2026-12-24';

it('is known as soon as any amount is, and 0 is one', () => {
  expect(hasEnergy(energyOf(DAY))).toBe(false);
  // What else is known says nothing about the energy.
  expect(hasEnergy(energyOf(DAY, { has_data: true, samples: 60, soc_last: 50 }))).toBe(false);
  for (const name of [
    ...(['pv_wh', 'house_wh', 'bought_wh'] as const),
    ...(['sold_wh', 'charged_wh', 'discharged_wh'] as const),
  ]) {
    expect(hasEnergy(energyOf(DAY, { [name]: 0 })), name).toBe(true);
  }
});
