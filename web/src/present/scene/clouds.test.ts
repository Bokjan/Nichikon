import { describe, expect, it } from 'vitest';
import { cloudsOf, DRIFT, greysOf, rainFrom } from './clouds';
import { highOf, LAYERS, strokesOf, WIDE } from './falling';
import { placesOf, type Room, USUAL_ROOM } from './places';
import { SHAPES } from './shapes';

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
  ['a high card', room(350, 1190, 92, 145, 170)],
  ['a very high card', room(350, 2090, 92, 145, 170)],
  ['a very high and wider card', room(450, 2050, 92, 176, 179)],
];

describe.each(ROOMS)('on %s', (_, room) => {
  const places = placesOf(room);
  const { texts, width, ground } = room;

  it('no cloud is behind the texts, wherever it goes', () => {
    for (const { x, y, width: wide, shape } of cloudsOf(places)) {
      const highest = y - (wide / SHAPES[shape].width) * SHAPES[shape].height;
      const isBeside = x - wide / 2 - DRIFT >= texts.right;
      const isBelow = highest >= texts.bottom;
      expect(isBeside || isBelow, `${shape} at ${x}, ${highest}`).toBe(true);
      // Not behind the line above them either, which is so far away.
      expect(highest).toBeGreaterThan(texts.top - 8);
      expect(y).toBeLessThan(ground);
    }
  });

  it('there are more clouds, the more of the sky they cover', () => {
    const count = (clouds: number) =>
      cloudsOf(places).filter(({ from, until }) => from <= clouds && clouds < until).length;
    expect(count(0)).toBe(0);
    expect(count(10)).toBeGreaterThan(0);
    expect(count(30)).toBeGreaterThan(count(10));
    expect(count(60)).toBeGreaterThan(count(30));
  });

  it('an overcast sky goes from side to side, also when it moves', () => {
    const greys = greysOf(places);
    expect(Math.min(...greys.map(({ x, width }) => x - width / 2))).toBeLessThan(-DRIFT);
    expect(Math.max(...greys.map(({ x, width }) => x + width / 2))).toBeGreaterThan(width + DRIFT);
    for (const { y } of greys) expect(y).toBeLessThan(ground);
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
