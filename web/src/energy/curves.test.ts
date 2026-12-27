import { describe, expect, it } from 'vitest';
import type { Power } from '../api/client';
import { colorAt } from '../charts/meaning';
import { visibleIn } from '../charts/switches';
import { BOTH_WAYS, inSignedKw } from './curves';

const power = {
  grid_power_w: [-3000, -4, 0, null, 4, 1200],
  battery_power_w: [2000, 4, 0, null, -4, -900],
} as unknown as Power;

describe('what goes both ways', () => {
  it('has above 0 what comes in, bought or charged, and below what goes out', () => {
    // What is 0 has no sign, which `toEqual` would notice.
    expect(inSignedKw(BOTH_WAYS.grid.of(power))).toEqual([3, 0.004, 0, null, -0.004, -1.2]);
    expect(inSignedKw(BOTH_WAYS.battery.of(power))).toEqual([2, 0.004, 0, null, -0.004, -0.9]);
    expect(power.grid_power_w[0], 'only for the charts').toBe(-3000);
    const sides = Object.values(BOTH_WAYS).map(({ keys }) => keys.map(({ side }) => side));
    expect(sides).toEqual([
      ['up', 'down'],
      ['up', 'down'],
    ]);
  });

  it.each([
    ['grid', '--grid', '--sold'],
    ['battery', '--battery', '--discharged'],
  ] as const)(
    'has the colour of each side in the chart of the %s, and near 0 that of its name',
    (name, above, below) => {
      const { keys, colors, of } = BOTH_WAYS[name];
      const series = [{ ...colors, values: inSignedKw(of(power)) }];
      const colorsOf = (off: readonly (typeof keys)[number]['place'][]) => {
        const [line] = visibleIn({ keys, series }, off).series;
        return line?.values.map((value) => value !== null && colorAt(line, value));
      };
      expect(colorsOf([])).toEqual([above, above, above, false, above, below]);
      // With a direction off, all of the line has the colour of the other one.
      expect(new Set(colorsOf([keys[0].place]))).toEqual(new Set([below, false]));
      expect(new Set(colorsOf([keys[1].place]))).toEqual(new Set([above, false]));
    },
  );
});
