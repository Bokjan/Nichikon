import { describe, expect, it } from 'vitest';
import { lightOf, onWay, placesOf, type Room, USUAL_ROOM } from './places';

function room(
  [width, pad]: [number, number],
  [top, right, bottom]: [number, number, number],
  [ground, depth]: [number, number],
): Room {
  return { width, pad, ground, depth, texts: { top, right, bottom } };
}

/** What was measured in a browser. */
const ROOMS: [string, Room][] = [
  ['a dashboard', USUAL_ROOM],
  ['a low dashboard', room([341, 16], [81, 140, 159], [527, 41])],
  ['a phone', room([364, 16], [71, 149, 131], [303, 44])],
  ['the smallest phone', room([302, 12], [67, 123, 121], [265, 37])],
  ['the same with large text', room([302, 12], [120, 123, 181], [326, 37])],
  [
    'a tablet that is almost large enough for two columns',
    room([644, 16], [71, 261, 145], [381, 58]),
  ],
  ['a dashboard with large text', room([587, 16], [108, 238, 200], [724, 58])],
];

describe.each(ROOMS)('the places on %s', (_, room) => {
  const places = placesOf(room);
  const { house, pole, battery, disc } = places;

  it('have nothing beyond the edges or in each other', () => {
    expect(pole.x - 19 * pole.scale).toBeGreaterThanOrEqual(0);
    expect(battery.x + 16 * battery.scale).toBeLessThanOrEqual(room.width - room.pad + 0.1);
    // The lower eaves of the house, and the pole and the battery beside them.
    expect(pole.x + 4).toBeLessThan(house.x - 118 * house.scale);
    expect(battery.x - 16 * battery.scale).toBeGreaterThan(house.x + 112 * house.scale);
    // The pole is the highest of them.
    expect(room.ground - 183 * pole.scale).toBeGreaterThan(room.texts.bottom - 4);
  });

  it('leave the texts free, on all of the way of the sun', () => {
    for (let part = 0; part <= 1; part += 0.05) {
      const { x, y } = onWay(places, part);
      expect(x - disc).toBeGreaterThanOrEqual(0);
      expect(x + disc).toBeLessThanOrEqual(room.width);
      expect(x - disc > room.texts.right || y - disc > room.texts.bottom).toBe(true);
    }
  });

  it('have the east on the right, as seen from the south of the house', () => {
    const [rise, noon, set] = [onWay(places, 0), onWay(places, 0.5), onWay(places, 1)];
    expect(rise.x).toBeGreaterThan(noon.x);
    expect(noon.x).toBeGreaterThan(set.x);
    expect(noon.y).toBeLessThan(Math.min(rise.y, set.y));
  });

  it('let the light fall on the panels', () => {
    for (const part of [0.05, 0.5, 0.95]) {
      const sun = onWay(places, part);
      const light = lightOf(places, sun);
      // Only a sun that has just come up is a little below them.
      expect(light.dy).toBeGreaterThan(-0.05);
      expect(sun.x + light.dx * light.length).toBeCloseTo(light.x);
      expect(sun.y + light.dy * light.length).toBeCloseTo(light.y);
      expect(light.half).toBeGreaterThan(0);
    }
  });
});

it('gives what is left of a high card to the sky, and a larger house', () => {
  const low = placesOf({ ...USUAL_ROOM, ground: 500 });
  const high = placesOf(USUAL_ROOM);
  expect(high.house.scale).toBeGreaterThan(low.house.scale);
  expect(high.battery.scale).toBe(low.battery.scale);
  const height = ({ way }: typeof low) => way.base - way.top;
  expect(height(high)).toBeGreaterThan(height(low));
});
