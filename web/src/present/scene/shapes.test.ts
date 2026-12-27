import { expect, it } from 'vitest';
import { SHAPES } from './shapes';

it.each(Object.entries(SHAPES))('the cloud "%s" is within its box', (_, shape) => {
  const { width, height, outline, puffs, front } = shape;
  for (const [x, y, radius] of puffs) {
    expect(x - radius).toBeGreaterThanOrEqual(0);
    expect(x + radius).toBeLessThanOrEqual(width);
    expect(y - radius).toBeGreaterThanOrEqual(-height);
  }
  for (const path of [outline, front]) {
    // The ends of all arcs.
    for (const [, x, y] of path.matchAll(/A\S+ \S+ 0 \d \d (\S+) ([^AVz]+)/g)) {
      expect(Number(x)).toBeGreaterThanOrEqual(0);
      expect(Number(x)).toBeLessThanOrEqual(width);
      expect(Number(y)).toBeGreaterThanOrEqual(-height);
      expect(Number(y)).toBeLessThanOrEqual(4);
    }
  }
  expect(outline.match(/A/g)?.length).toBeGreaterThan(8);
});
