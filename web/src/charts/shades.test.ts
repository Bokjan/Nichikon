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

/** Red, green and blue as amounts of light, from 0 to 1. */
const lightOf = (color: string) =>
  [1, 3, 5].map((at) => {
    const value = Number.parseInt(color.slice(at, at + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });

/** How light a colour is to the eye, from 0 to 1, as in OKLab. */
function lightness(color: string): number {
  const [r = 0, g = 0, b = 0] = lightOf(color);
  return (
    0.2104542553 * Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b) +
    0.793617785 * Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b) -
    0.0040720468 * Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
  );
}

/** The contrast of two colours as in WCAG. */
function contrast(one: string, other: string): number {
  const [light = 0, dark = 0] = [one, other]
    .map((color) => {
      const [r = 0, g = 0, b = 0] = lightOf(color);
      return 0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05;
    })
    .sort((a, b) => b - a);
  return light / dark;
}

describe('the shades', () => {
  /** What the style sheet says of a name in the light and in the dark, which only has what differs. */
  const [light = '', dark = ''] = tokens.split('@media screen and (prefers-color-scheme: dark)');
  const read = (name: string, isDark: boolean): string => {
    const find = (sheet: string) => new RegExp(`--${name}: ([^;]+);`).exec(sheet)?.[1];
    const value = (isDark ? find(dark) : undefined) ?? find(light) ?? '';
    return value.replace(/var\(--([\w-]+)\)/g, (_, other) => read(other, isDark));
  };
  const all = [false, true].flatMap((isDark) =>
    ['solar', 'grid', 'house'].map((name) => ({
      name,
      steps: read(`${name}-shades`, isDark).split(/\s+/).map(lightness),
    })),
  );

  const unknowns = [...tokens.matchAll(/--unknown: ([^;]+);/g)].map(([, color = '']) => color);

  it('are there for three amounts, in the light and in the dark', () => {
    expect(all[0]?.steps).not.toEqual(all[3]?.steps);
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

  it.each([false, true])('of the sun can be written on, in the dark: %s', (isDark) => {
    const written = ['few', 'few', 'few', 'few', 'some', 'much', 'much'];
    for (const [step, name] of written.entries()) {
      const pair = [read(`solar-${step}`, isDark), read(`on-solar-${name}`, isDark)] as const;
      expect(contrast(...pair), pair.join(' ')).toBeGreaterThan(4.5);
    }
  });
});
