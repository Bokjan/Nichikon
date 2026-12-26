import { knowsZone, offsetIn } from '../../format';

/** What the light is like. Between two of them, the colours are mixed. */
export type Phase = 'night' | 'dawn' | 'morning' | 'day' | 'evening' | 'dusk';

/** What the sky looks like at some time. */
export interface Hour {
  /** The two phases that it lies between, and how far it is from the first one to the second, from 0 to 1. */
  readonly from: Phase;
  readonly to: Phase;
  readonly part: number;
  /** Whether the sun is up. Otherwise, the moon is. */
  readonly isDay: boolean;
  /**
   * How far each of them is on its way across the sky, from 0 to 1. While one of them is not up, it stays where it went
   * down, and is where it comes up in time for that.
   */
  readonly sun: number;
  readonly moon: number;
  /** How well the stars can be seen, from 0 to 1. */
  readonly stars: number;
}

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;
/** That of Japan, where the device is sold, for a browser that does not know the time zone of the home. */
const USUAL_OFFSET_MS = 9 * HOUR_MS;

/** The middle of Japan, in degrees, and the longitude that its clocks go by. */
const LATITUDE = 35.5;
const LONGITUDE = 137;
const CLOCK_LONGITUDE = 135;
/** Of the middle of the sun, in degrees, when its upper edge is at the horizon, which the air lifts. */
const HEIGHT_AT_RISE = -0.833;

const radians = (degrees: number) => (degrees * Math.PI) / 180;

/**
 * When the sun rises and sets on a day of the year, in hours of the clock. Right to a few minutes in the middle of Japan,
 * and up to an hour or so off at its ends.
 */
export function daylight(dayOfYear: number): { rise: number; set: number } {
  const sinceSpring = (2 * Math.PI * (dayOfYear - 81)) / 365;
  const declination = radians(23.45) * Math.sin(sinceSpring);
  // The equation of time: the sun is not at its highest at the same time every day.
  const minutesAhead =
    9.87 * Math.sin(2 * sinceSpring) - 7.53 * Math.cos(sinceSpring) - 1.5 * Math.sin(sinceSpring);
  const noon = 12 - (LONGITUDE - CLOCK_LONGITUDE) / 15 - minutesAhead / 60;
  const latitude = radians(LATITUDE);
  const angle = Math.acos(
    (Math.sin(radians(HEIGHT_AT_RISE)) - Math.sin(latitude) * Math.sin(declination)) /
      (Math.cos(latitude) * Math.cos(declination)),
  );
  const half = (angle * 12) / Math.PI;
  return { rise: noon - half, set: noon + half };
}

type Step = readonly [hours: number, phase: Phase];
/** From how many hours after sunrise on something begins. Before the first one it is night. */
const MORNING: readonly Step[] = [
  [-2.4, 'night'],
  [-0.6, 'dawn'],
  [0.6, 'morning'],
  [2.4, 'day'],
];
/** The same before sunset. */
const EVENING: readonly Step[] = [
  [-2.6, 'night'],
  [-0.7, 'dusk'],
  [0.5, 'evening'],
  [2.4, 'day'],
];

function phasesAt(up: number, steps: readonly Step[]): Pick<Hour, 'from' | 'to' | 'part'> {
  const next = steps.findIndex(([hours]) => up < hours);
  const [last, following] = [steps.at(next - 1), steps[next]];
  if (next <= 0 || !last || !following) {
    const phase = next === 0 ? 'night' : 'day';
    return { from: phase, to: phase, part: 0 };
  }
  const part = (up - last[0]) / (following[0] - last[0]);
  return { from: last[1], to: following[1], part };
}

const within = (value: number) => Math.min(Math.max(value, 0), 1);

/**
 * What the sky of a home looks like, by its clock. It is decoration: where the home is and what the weather is like
 * are not known.
 */
export function hourAt(time: number, timeZone: string): Hour {
  const offset = knowsZone(timeZone) ? offsetIn(timeZone)(time) : USUAL_OFFSET_MS;
  // As if the clock of the home were that of UTC.
  const local = time + offset;
  const midnight = Math.floor(local / DAY_MS) * DAY_MS;
  const hour = (local - midnight) / HOUR_MS;
  const dayOfYear = (midnight - Date.UTC(new Date(midnight).getUTCFullYear(), 0, 0)) / DAY_MS;

  const { rise, set } = daylight(dayOfYear);
  const isMorning = hour < (rise + set) / 2;
  // Hours for which the sun has been up, or still will be. Negative at night.
  const up = isMorning ? hour - rise : set - hour;
  const isDay = up >= 0;
  const night = 24 - (set - rise);
  return {
    ...phasesAt(up, isMorning ? MORNING : EVENING),
    isDay,
    sun: isDay ? (hour - rise) / (set - rise) : isMorning ? 0 : 1,
    moon: isDay ? (isMorning ? 1 : 0) : ((hour - set + 24) % 24) / night,
    // From 0.7 hours after sunset on, for 1.2 hours.
    stars: within((-up - 0.7) / 1.2),
  };
}
