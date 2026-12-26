import { describe, expect, it } from 'vitest';
import { EDGES, edgesOf, outlineOf, sourcesOf, targetsOf, totalOf, widthOf } from './bands';

const powers = (
  pv_power_w: number | null,
  grid_power_w: number | null,
  battery_power_w: number | null,
  house_power_w: number | null,
) => ({ pv_power_w, grid_power_w, battery_power_w, house_power_w });
type Powers = ReturnType<typeof powers>;

const total = (all: Powers) => totalOf(sourcesOf(all), targetsOf(all));
const width = (all: Powers) => widthOf(sourcesOf(all), targetsOf(all));
/** How wide each band is at its end and in the middle. */
const bands = (ends: ReturnType<typeof sourcesOf>, width: number) => {
  const edges = edgesOf(ends, width);
  return ends.map((_, index) => {
    const [a = 0, b = 0, c = 0, d = 0] = edges.slice(index * EDGES, (index + 1) * EDGES);
    return { end: b - a, middle: d - c, from: c, to: d, centre: (a + b) / 2 };
  });
};

describe('the ends of the bands', () => {
  it('are always at the same places, whatever flows where', () => {
    const names = (all: Powers) =>
      [sourcesOf(all), targetsOf(all)].map((ends) =>
        ends.map(({ name, watts }) => `${name} ${watts}`),
      );
    expect(names(powers(240, -30, -430, 700))).toEqual([
      ['放電 430', '発電 240', '買電 30'],
      ['充電 0', '消費 700', '売電 0'],
    ]);
    expect(names(powers(4200, 750, 2600, 850))).toEqual([
      ['放電 0', '発電 4200', '買電 0'],
      ['充電 2600', '消費 850', '売電 750'],
    ]);
  });

  it('do not take what is not known for nothing', () => {
    const none = powers(null, null, null, null);
    for (const ends of [sourcesOf(none), targetsOf(none)]) {
      expect(ends.map(({ watts }) => watts)).toEqual([null, null, null]);
    }
  });
});

describe('the total', () => {
  it('is that of the sources, if it is also what goes out', () => {
    expect(total(powers(240, -30, -430, 700))).toBe('0.70');
    expect(total(powers(0, -12_340, -12_340, 24_680))).toBe('24.68');
    expect(total(powers(0, 0, 0, 0))).toBe('0.00');
  });

  it('is left out as long as the powers do not add up', () => {
    // A kettle was switched on, and the battery does not know yet.
    expect(total(powers(240, -30, -430, 1900))).toBeNull();
    expect(total(powers(240, -30, -430, 740))).toBeNull();
    expect(total(powers(240, -30, -430, 660))).toBeNull();
  });

  it('stays, with what comes in, if they are only not of the same moment', () => {
    // The most that was measured are 26 W.
    expect(total(powers(3210, 0, 2000, 1236))).toBe('3.21');
    expect(total(powers(3210, 0, 2000, 1184))).toBe('3.21');
    expect(total(powers(240, -30, -430, 730))).toBe('0.70');
    expect(total(powers(240, -30, -430, 670))).toBe('0.70');
  });

  it('is not nothing beside something, and not something beside nothing', () => {
    expect(total(powers(20, 0, 0, 0))).toBeNull();
    expect(total(powers(0, 0, 0, 20))).toBeNull();
    // Three times 0.00 above, and together more than that.
    expect(total(powers(4, -4, -4, 12))).toBeNull();
    expect(total(powers(4, -4, -4, 4))).toBe('0.00');
  });

  it('is left out if one of them is not known, even if the others would fit', () => {
    for (const all of [
      powers(null, -30, -430, 460),
      powers(500, null, 0, 500),
      powers(500, 0, null, 500),
      powers(500, 0, 0, null),
    ]) {
      expect(total(all)).toBeNull();
    }
  });

  it('may differ from several rounded numbers together, but never from a single one above it', () => {
    // 0.24 + 0.43 + 0.03 are 0.70, and all of it is 0.71.
    expect(total(powers(244, -34, -433, 711))).toBe('0.71');
    // 0.50 and nothing else is above it, and 0.51 below.
    expect(total(powers(0, -501, -4, 505))).toBe('0.50');
  });
});

describe('the bands', () => {
  it('share the middle by their power, each side by its own sum', () => {
    const all = powers(4000, 0, 2000, 1000);
    const wide = width(all);
    const [charged, used, sold] = bands(targetsOf(all), wide);
    const [, solar] = bands(sourcesOf(all), wide);
    expect(solar?.middle).toBeCloseTo(wide);
    expect((charged?.middle ?? 0) + (used?.middle ?? 0)).toBeCloseTo(wide - 0.8);
    // But for what each of them has at least.
    expect((charged?.middle ?? 0) - 2).toBeCloseTo(2 * ((used?.middle ?? 0) - 2));
    expect(sold).toMatchObject({ end: 0, middle: 0 });
  });

  it('follow each other from left to right, and stay within the picture', () => {
    for (const all of [
      powers(12_340, 5000, 4000, 3340),
      powers(5, -12_340, -5, 12_350),
      powers(30, -30, -30, 90),
    ]) {
      for (const ends of [sourcesOf(all), targetsOf(all)]) {
        const some = bands(ends, width(all)).filter(({ middle }) => middle > 0);
        expect(some[0]?.from).toBeGreaterThanOrEqual(-1e-9);
        expect(some.at(-1)?.to).toBeLessThanOrEqual(100 + 1e-9);
        for (const [index, { from }] of some.slice(1).entries()) {
          expect(from).toBeGreaterThan(some[index]?.to ?? 100);
        }
      }
    }
  });

  it('leave room for each other at their ends, with the same shares as in the middle', () => {
    const all = powers(12_000, 2000, 8000, 2000);
    const [charged, used, sold] = bands(targetsOf(all), width(all));
    expect(charged?.end).toBeCloseTo(27);
    expect(used?.end).toBeCloseTo(sold?.end ?? 0);
    expect((charged?.end ?? 0) / (used?.end ?? 1)).toBeCloseTo(
      (charged?.middle ?? 0) / (used?.middle ?? 1),
    );
    expect([charged, used, sold].map((band) => Math.round(band?.centre ?? 0))).toEqual([
      17, 50, 83,
    ]);
  });

  it('can be seen from what is shown as more than nothing', () => {
    const [discharged, , bought] = bands(sourcesOf(powers(0, -30, -24_650, 24_680)), 100);
    expect(bought?.end).toBeGreaterThanOrEqual(2);
    expect(bought?.middle).toBeGreaterThanOrEqual(2);
    expect(discharged?.middle).toBeLessThan(98);
    expect(bands(sourcesOf(powers(0, -4, -500, 504)), 100)[2]).toMatchObject({ end: 0, middle: 0 });
  });

  it('have no size at all if nothing flows or nothing is known', () => {
    for (const all of [powers(0, 0, 0, 0), powers(null, null, null, null)]) {
      for (const ends of [sourcesOf(all), targetsOf(all)]) {
        const edges = edgesOf(ends, width(all));
        expect(edges.every(Number.isFinite)).toBe(true);
        for (const at of [0, 1, 2]) {
          expect(outlineOf(edges.slice(at * EDGES, (at + 1) * EDGES), true)).toBe('');
        }
      }
    }
  });

  it('claim no shares on a side of which something is not known, and all of them on the other', () => {
    const none = { end: 0, middle: 0 };
    const cases: [Powers, isAboveKnown: boolean, isBelowKnown: boolean][] = [
      [powers(null, -30, -430, 700), false, true],
      [powers(1000, 0, 0, null), true, false],
      // Both of these can come in or go out.
      [powers(1000, null, 0, 1000), false, false],
      [powers(1000, 0, null, 1000), false, false],
    ];
    for (const [all, ...known] of cases) {
      for (const [index, ends] of [sourcesOf(all), targetsOf(all)].entries()) {
        const some = bands(ends, width(all));
        if (!known[index]) for (const band of some) expect(band).toMatchObject(none);
        else expect(some.some(({ middle }) => middle > 0)).toBe(true);
      }
    }
  });

  it('are as wide together as the side that is known', () => {
    expect(width(powers(null, 0, 0, 3000))).toBe(width(powers(3000, 0, 0, 3000)));
    expect(width(powers(3000, null, 0, 3000))).toBe(48);
  });

  it('have their ends away from the middle', () => {
    expect(outlineOf([10, 20, 30, 50], true)).toBe('M10 0C10 50 30 50 30 100H50C50 50 20 50 20 0Z');
    expect(outlineOf([10, 20, 30, 50], false)).toBe(
      'M10 100C10 50 30 50 30 0H50C50 50 20 50 20 100Z',
    );
  });

  it('are wider together with more power, up to all there is', () => {
    const widths = [0, 300, 700, 3000, 6000, 24_680].map((watts) =>
      width(powers(watts, 0, 0, watts)),
    );
    expect(widths).toEqual([...widths].sort((a, b) => a - b));
    expect([widths[0], widths.at(-2), widths.at(-1)]).toEqual([48, 100, 100]);
  });
});
