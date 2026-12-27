import { describe, expect, it } from 'vitest';
import type { Power } from '../api/client';
import { shortCharges } from './shortCharge';

/** What the panels generate and what goes into the battery, with a house that uses 200 W. In W, by the minute. */
type Minute = readonly [solar: number | null, battery: number | null] | null;
const powerOf = (minutes: readonly Minute[], step_s = 60) => {
  const of = (get: (solar: number, battery: number) => number) =>
    minutes.map((minute) => {
      const [solar, battery] = minute ?? [null, null];
      return solar === null || battery === null ? null : get(solar, battery);
    });
  return {
    step_s,
    pv_power_w: of((solar) => solar),
    battery_power_w: of((_, battery) => battery),
    grid_power_w: of((solar, battery) => solar - battery - 200),
  } as unknown as Power;
};
const NIGHT: Minute = [0, -200];
const CHARGE: Minute = [0, 3000];
const found = (...minutes: Minute[]) =>
  shortCharges(powerOf(minutes)).map(({ from, to }) => [from, to]);
const times = (count: number, minute: Minute) => Array<Minute>(count).fill(minute);

describe('a short charge from the grid', () => {
  it('is found in one minute, and in two of which each has a part', () => {
    expect(found(NIGHT, CHARGE, NIGHT)).toEqual([[1, 2]]);
    expect(found(NIGHT, [0, 1900], [0, 1000], NIGHT)).toEqual([[1, 3]]);
    // A few seconds of a minute are too little to change the scale.
    expect(found(NIGHT, CHARGE, [0, 250], NIGHT)).toEqual([[1, 2]]);
  });

  it('has up to five minutes, and not six or hours', () => {
    expect(found(NIGHT, ...times(5, CHARGE), NIGHT)).toEqual([[1, 6]]);
    expect(found(NIGHT, ...times(6, CHARGE), NIGHT)).toEqual([]);
    expect(found(NIGHT, ...times(180, CHARGE), NIGHT)).toEqual([]);
  });

  it('is nothing that the house uses', () => {
    const kettle = { ...powerOf(times(3, NIGHT)), grid_power_w: [0, -3000, 0] };
    expect(shortCharges(kettle)).toEqual([]);
    // Something beside a charge from the panels.
    const oven = { ...powerOf(times(3, [2000, 1900])), grid_power_w: [0, -2000, 0] };
    expect(shortCharges(oven)).toEqual([]);
  });

  it('is more than what the panels generate', () => {
    expect(found([1000, 800], [1000, 3000], [1000, 800])).toEqual([[1, 2]]);
    // A cloud, for which the values were not read at the same moment.
    expect(found([3000, 2800], [2600, 2850], [2600, 2400])).toEqual([]);
    // Without anything bought, it cannot be from there.
    const sold = { ...powerOf([NIGHT, CHARGE, NIGHT]), grid_power_w: [0, 0, 0] };
    expect(shortCharges(sold)).toEqual([]);
  });

  it('ends where nothing is known', () => {
    expect(found(CHARGE, null, CHARGE, CHARGE, NIGHT)).toEqual([
      [0, 1],
      [2, 4],
    ]);
    expect(found(...times(4, CHARGE), ...times(60, null))).toEqual([[0, 4]]);
    const solar = { ...powerOf([NIGHT, CHARGE, NIGHT]), pv_power_w: [0, null, 0] };
    expect(shortCharges(solar)).toEqual([]);
  });

  it('is one as long as it goes on and is not longer, and at both ends of the day', () => {
    expect(found(NIGHT, CHARGE)).toEqual([[1, 2]]);
    expect(found(NIGHT, ...times(6, CHARGE))).toEqual([]);
    expect(found(CHARGE, NIGHT, CHARGE)).toEqual([
      [0, 1],
      [2, 3],
    ]);
    expect(found()).toEqual([]);
  });

  it('is not looked for in longer steps', () => {
    expect(shortCharges(powerOf([NIGHT, CHARGE, NIGHT], 900))).toEqual([]);
    expect(shortCharges(powerOf([NIGHT, CHARGE, NIGHT], 3600))).toEqual([]);
  });
});
