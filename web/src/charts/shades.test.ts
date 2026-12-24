import { describe, expect, it } from 'vitest';
import tokens from '../styles/tokens.css?raw';
import { edgesOf } from './shades';

describe('the edges of cells', () => {
  it('are whole pixels without holes between them', () => {
    const { at, gap } = edgesOf(640, 365, 2);
    expect([at[0], at.at(-1)]).toEqual([0, 640]);
    expect(at.every(Number.isInteger)).toBe(true);
    expect(at.every((edge, index) => index === 0 || edge > (at[index - 1] ?? 0))).toBe(true);
    expect(gap).toBe(0);
  });

  it('leave a gap where there is room for one', () => {
    expect(edgesOf(620, 31, 2).gap).toBe(2);
    expect(edgesOf(620, 31, 1).gap).toBe(1);
    expect(edgesOf(120, 31, 1).gap).toBe(0);
  });
});

/** How light a colour is to the eye, from 0 to 1, as in OKLab. */
function lightness(color: string): number {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((at) => {
    const value = Number.parseInt(color.slice(at, at + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return (
    0.2104542553 * Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b) +
    0.793617785 * Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b) -
    0.0040720468 * Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
  );
}

describe('the shades', () => {
  const all = [...tokens.matchAll(/--(\w+)-shades: ([^;]+);/g)].map(([, name, colors = '']) => ({
    name,
    steps: colors.split(/\s+/).map(lightness),
  }));

  const unknowns = [...tokens.matchAll(/--unknown: ([^;]+);/g)].map(([, color = '']) => color);

  it('are there for three amounts, in the light and in the dark', () => {
    const names = ['solar', 'grid', 'house'];
    expect(all.map(({ name }) => name)).toEqual([...names, ...names]);
    expect(all.every(({ steps }) => steps.length === 7)).toBe(true);
  });

  it('go away from the background in steps that can be told apart', () => {
    const steps = (isDark: boolean) => all.slice(isDark ? 3 : 0, isDark ? 6 : 3);
    for (const isDark of [false, true]) {
      for (const { name, steps: values } of steps(isDark)) {
        const changes = values.slice(1).map((value, at) => value - (values[at] ?? 0));
        const smallest = Math.min(...changes.map((change) => (isDark ? change : -change)));
        expect(smallest, `${name}`).toBeGreaterThan(0.07);
        // Between two of them: nobody can take what is not known for an amount.
        const unknown = lightness(unknowns[isDark ? 1 : 0] ?? '');
        const nearest = Math.min(...values.map((value) => Math.abs(value - unknown)));
        expect(nearest, `unknown and ${name}`).toBeGreaterThan(0.035);
      }
    }
  });
});
