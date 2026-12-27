import { describe, expect, it } from 'vitest';
import { ceilingOf, cloudsOf, DRIFT, rainFrom } from './clouds';
import { highOf, LAYERS, strokesOf, WIDE } from './falling';
import { placesOf, type Room, USUAL_ROOM } from './places';

const room = (width: number, ground: number, top: number, right: number, bottom: number): Room => ({
  ...{ width, pad: 16, ground, depth: 44 },
  texts: { top, right, bottom },
});

/** As they were measured. */
const ROOMS: [string, Room][] = [
  ['a small phone', room(300, 269, 72, 121, 144)],
  ['a phone', room(362, 316, 72, 145, 150)],
  ['a low card', room(430, 340, 71, 175, 141)],
  ['a dashboard', USUAL_ROOM],
];

describe.each(ROOMS)('on %s', (_, room) => {
  const places = placesOf(room);
  const { texts, width, ground } = room;

  it('no cloud is behind the texts, wherever it goes', () => {
    for (const { x, y, width: wide } of cloudsOf(places)) {
      const isBeside = x - wide / 2 - DRIFT >= texts.right;
      const isBelow = y - wide * 0.2 >= texts.bottom;
      expect(isBeside || isBelow).toBe(true);
      expect(y - wide * 0.2).toBeGreaterThan(texts.top - 14);
      expect(x).toBeLessThan(width);
      expect(y).toBeLessThan(ground);
    }
  });

  it('there are more clouds, the more of the sky they cover', () => {
    const count = (clouds: number) => cloudsOf(places).filter(({ from }) => from <= clouds).length;
    expect(count(0)).toBe(0);
    expect(count(10)).toBeGreaterThan(0);
    expect(count(30)).toBeGreaterThan(count(10));
    expect(count(60)).toBeGreaterThan(count(30));
  });

  it('the ceiling goes from side to side, also when it moves', () => {
    for (const { path, height } of ceilingOf(places)) {
      const ends = [...path.matchAll(/A\S+ \S+ 0 0 0 (\S+) (\S+?)(?=A|V)/g)];
      expect(Number(ends.at(-1)?.[1])).toBeCloseTo(width + 2 * DRIFT, 0);
      for (const [, , y] of ends) expect(Number(y)).toBeLessThanOrEqual(height);
      expect(height).toBeLessThan(ground);
    }
  });

  it('nothing falls behind the texts', () => {
    const { left, beside, usual } = rainFrom(places);
    expect(beside).toBeGreaterThan(texts.bottom);
    // What begins higher is beside them.
    if (usual < texts.bottom) expect(left).toBeGreaterThan(texts.right);
    expect(usual).toBeLessThan(ground);
  });
});

it('what falls is within its pattern, and more of it with each layer', () => {
  for (const what of ['rain', 'snow'] as const) {
    const counts = LAYERS.map((layer) => {
      const all = strokesOf(what, layer).flatMap(({ at }) => at);
      for (const { x, y } of all) {
        expect(x >= 0 && x < WIDE && y >= 0 && y < highOf(what, layer)).toBe(true);
      }
      return all.length;
    });
    expect(counts).toEqual([...counts].sort((a, b) => a - b));
  }
});
