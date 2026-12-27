/*
 * Where the moon is and what it looks like, by the largest terms of the usual series (Meeus, Astronomical Algorithms,
 * chapters 25 and 47). Counting months of the same length from one new moon would be wrong by more than half a day,
 * because the moon does not go at the same speed all the time.
 */

import { type Observer, radians } from './observer';

const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;
/** Noon of 1 January 2000, from which the series count. That their clock is a minute ahead of ours does not matter. */
const START = Date.UTC(2000, 0, 1, 12);
const DAYS_OF_CENTURY = 36_525;

const sin = (degrees: number) => Math.sin(radians(degrees));
const cos = (degrees: number) => Math.cos(radians(degrees));
const degrees = (angle: number) => (angle * 180) / Math.PI;

/**
 * How much each term adds, in degrees, and how often it has the angle between moon and sun, the anomaly of the sun, that
 * of the moon, and the distance of the moon from its node.
 */
type Term = readonly [size: number, apart: number, sun: number, moon: number, node: number];
const LONGITUDE: readonly Term[] = [
  [6.2888, 0, 0, 1, 0],
  [1.274, 2, 0, -1, 0],
  [0.6583, 2, 0, 0, 0],
  [0.2136, 0, 0, 2, 0],
  [-0.1851, 0, 1, 0, 0],
  [-0.1143, 0, 0, 0, 2],
  [0.0588, 2, 0, -2, 0],
  [0.0571, 2, -1, -1, 0],
  [0.0533, 2, 0, 1, 0],
  [0.0458, 2, -1, 0, 0],
  [-0.0409, 0, 1, -1, 0],
  [-0.0347, 1, 0, 0, 0],
  [-0.0304, 0, 1, 1, 0],
  [0.0153, 2, 0, 0, -2],
];
const LATITUDE: readonly Term[] = [
  [5.1281, 0, 0, 0, 1],
  [0.2806, 0, 0, 1, 1],
  [0.2777, 0, 0, 1, -1],
  [0.1732, 2, 0, 0, -1],
  [0.0554, 2, 0, -1, 1],
  [0.0463, 2, 0, -1, -1],
  [0.0326, 2, 0, 0, 1],
  [0.0172, 0, 0, 2, 1],
];

/** Seen from the middle of the earth, along the way of the sun and to the north of it, in degrees. */
function positionAt(time: number) {
  const centuries = (time - START) / DAY_MS / DAYS_OF_CENTURY;
  const apart = 297.8502 + 445_267.1114 * centuries;
  const sunAnomaly = 357.5291 + 35_999.0503 * centuries;
  const moonAnomaly = 134.9634 + 477_198.8675 * centuries;
  const node = 93.2721 + 483_202.0175 * centuries;
  const sum = (terms: readonly Term[]) =>
    terms.reduce(
      (total, [size, d, s, m, n]) =>
        total + size * sin(d * apart + s * sunAnomaly + m * moonAnomaly + n * node),
      0,
    );
  return {
    longitude: 218.3165 + 481_267.8812 * centuries + sum(LONGITUDE),
    latitude: sum(LATITUDE),
    /** By how much it is lower for somebody on the ground than from the middle of the earth, at the horizon. */
    parallax:
      0.9508 +
      0.0518 * cos(moonAnomaly) +
      0.0095 * cos(2 * apart - moonAnomaly) +
      0.0078 * cos(2 * apart) +
      0.0028 * cos(2 * moonAnomaly),
    sunLongitude:
      280.4608 + 36_000.7698 * centuries + 1.9146 * sin(sunAnomaly) + 0.02 * sin(2 * sunAnomaly),
  };
}

export interface MoonPhase {
  /** How much of its disc is lit, from 0 to 1. */
  readonly lit: number;
  /** Whether that becomes more. */
  readonly isWaxing: boolean;
  /** How far it is ahead of the sun, in degrees from 0 to 360: 0 is new, 90 the first quarter, 180 full. */
  readonly ahead: number;
}

/** What the moon looks like. The moments of its phases are right to ten minutes. */
export function phaseAt(time: number): MoonPhase {
  const { longitude, latitude, sunLongitude } = positionAt(time);
  const ahead = (((longitude - sunLongitude) % 360) + 360) % 360;
  return { lit: (1 - cos(latitude) * cos(ahead)) / 2, isWaxing: ahead < 180, ahead };
}

/** How much the air lifts what is at the horizon, in degrees. */
const LIFTED = 0.5667;

/** How high the middle of the moon seems to be above the horizon, in degrees. Only right near to it. */
function heightAt(time: number, { latitude, longitude }: Observer): number {
  const moon = positionAt(time);
  const days = (time - START) / DAY_MS;
  const tilt = 23.4393 - 0.013 * (days / DAYS_OF_CENTURY);
  const declination = Math.asin(
    sin(moon.latitude) * cos(tilt) + cos(moon.latitude) * sin(tilt) * sin(moon.longitude),
  );
  const ascension = Math.atan2(
    sin(moon.longitude) * cos(tilt) - Math.tan(radians(moon.latitude)) * sin(tilt),
    cos(moon.longitude),
  );
  // How far the earth has turned.
  const turned = radians(280.4606 + 360.985_647_4 * days + longitude);
  const height = Math.asin(
    sin(latitude) * Math.sin(declination) +
      cos(latitude) * Math.cos(declination) * Math.cos(turned - ascension),
  );
  return degrees(height) - moon.parallax + LIFTED;
}

/** Longer than it is up anywhere in Japan, where it is up and down for at least seven hours each. */
const LONGEST_MS = 24 * HOUR_MS;

/**
 * When the moon that is up now rose, and when it sets. `null` if it is not up. As in Japanese almanacs, it is its middle
 * that counts. That this can be on another day, and that there are days without one of them, makes no difference here.
 */
export function moonUpAt(time: number, observer: Observer): { rise: number; set: number } | null {
  const isUp = (at: number) => heightAt(at, observer) >= 0;
  if (!isUp(time)) return null;
  const end = (direction: 1 | -1) => {
    let step = HOUR_MS;
    let last = time;
    while (Math.abs(last - time) < LONGEST_MS && isUp(last + direction * step)) {
      last += direction * step;
    }
    // Between `last` and an hour from there. To the second, so that it is the same in each minute.
    while (step > 1000) {
      step /= 2;
      if (isUp(last + direction * step)) last += direction * step;
    }
    return last;
  };
  return { rise: end(-1), set: end(1) };
}
