import { describe, expect, it } from 'vitest';
import { energyScale, signedEnergyScale } from '../charts/axis';
import { fitting, type Weighed } from './fit';

/** In kWh. Those after a gap are negative here, so that a test shows which they are. */
const list = (values: readonly (number | null)[], change: Partial<Weighed> = {}): Weighed => ({
  values: values.map((value) => value && Math.abs(value) * 1000),
  isSummed: values.map((value) => value !== null && value < 0),
  isOpen: false,
  ...change,
});
const most = (values: readonly (number | null)[], change?: Partial<Weighed>) =>
  fitting([list(values, change)], energyScale).max;

describe('the scale of bars with the energy of a gap', () => {
  it('has room for one that is only a little higher', () => {
    // The others need 30.
    expect(most([28, 25, -31])).toBe(40);
    expect(most([28, 25, -45])).toBe(60);
  });

  it('leaves out one that is more than 1.5 times as high', () => {
    expect(most([28, 25, -45.1])).toBe(30);
    expect(most([28, 25, -200])).toBe(30);
  });

  it('never leaves out one without a gap', () => {
    expect(most([10, 200])).toBe(200);
  });

  it('is measured by the others alone, and not by one that fits', () => {
    // Up to 30 of 20 fit. With them, the next one would do so as well, and then the last one.
    expect(most([19, -29, -44, -70])).toBe(30);
    expect(most([28, -45, -80])).toBe(60);
  });

  it('is made for them if there is nothing else that is over', () => {
    expect(most([-80, null])).toBe(80);
    expect(most([-80, 1], { isOpen: true })).toBe(80);
    expect(most([-80, 1])).toBe(1);
  });

  it('looks at both sides of 0 on their own', () => {
    const sides = (down: number) =>
      fitting(
        [list([9, 8, 7], { side: 'up' }), list([4, 4, down], { side: 'down' })],
        ([up = [], down = []]) => signedEnergyScale(up, down),
      );
    // Down to 5 below, up to 10 above.
    expect([sides(-7.5).min, sides(-7.6).min]).toEqual([-10, -5]);
  });

  it('counts those of all lists', () => {
    expect(fitting([list([5, -14]), list([10, 10])], energyScale).max).toBe(15);
    expect(fitting([list([5, -14]), list([5, 5])], energyScale).max).toBe(6);
  });
});
