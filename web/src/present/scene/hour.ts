import { knowsZone, offsetIn } from '../../format';
import { moonUpAt, phaseAt } from './moon';
import { MIDDLE_OF_JAPAN, type Observer, radians } from './observer';

/** What the light is like. Between two of them, the colours are mixed. */
export type Phase = 'night' | 'dawn' | 'morning' | 'day' | 'evening' | 'dusk';

export interface Moon {
  /** How far it is on its way across the sky, from where it rose to where it sets, from 0 to 1. */
  readonly way: number;
  /** How much of it is lit, from 0 to 1, and whether that becomes more. */
  readonly lit: number;
  readonly isWaxing: boolean;
  /**
   * How well it can be seen, from 0 to 1. It is 0 whenever the moon comes or goes, so it neither appears at once nor
   * has to be anywhere while it is not there.
   */
  readonly clear: number;
}

/** What the sky looks like at some time. */
export interface Hour {
  /** The two phases that it lies between, and how far it is from the first one to the second, from 0 to 1. */
  readonly from: Phase;
  readonly to: Phase;
  readonly part: number;
  /** Whether the sun is up. */
  readonly isDay: boolean;
  /**
   * How far the sun is on its way across the sky, from 0 to 1. While it is not up, it stays where it went down, and is
   * where it comes up in time for that.
   */
  readonly sun: number;
  /** `null` if there is none to be seen: it is not up, too thin, or the sun is up as well. */
  readonly moon: Moon | null;
  /** How well the stars can be seen, from 0 to 1. */
  readonly stars: number;
}

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;
/** That of Japan, where the device is sold, for a browser that does not know the time zone of the home. */
const USUAL_OFFSET_MS = 9 * HOUR_MS;

/** The longitude that the clocks of Japan go by, in degrees. */
const CLOCK_LONGITUDE = 135;
/** Of the middle of the sun, in degrees, when its upper edge is at the horizon, which the air lifts. */
const HEIGHT_AT_RISE = -0.833;

/**
 * When the sun rises and sets on a day of the year, in hours of the clock of Japan. Right to a few minutes for the place
 * that is given. Those of the middle of Japan are up to an hour or so off at its ends.
 */
export function daylight(
  dayOfYear: number,
  observer: Observer = MIDDLE_OF_JAPAN,
): { rise: number; set: number } {
  const sinceSpring = (2 * Math.PI * (dayOfYear - 81)) / 365;
  const declination = radians(23.45) * Math.sin(sinceSpring);
  // The equation of time: the sun is not at its highest at the same time every day.
  const minutesAhead =
    9.87 * Math.sin(2 * sinceSpring) - 7.53 * Math.cos(sinceSpring) - 1.5 * Math.sin(sinceSpring);
  const noon = 12 - (observer.longitude - CLOCK_LONGITUDE) / 15 - minutesAhead / 60;
  const latitude = radians(observer.latitude);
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

/** Less of the moon than this is not drawn, and a little more only faintly. */
const THINNEST = 0.02;
const FAINT = 0.003;
/** How long it takes to come out after it has risen or the sun has set, and to go again, in hours. */
const COMES_OUT = 0.4;

/** The moon, at a time when the sun has been down, or still will be, for so many hours, whichever is less. */
function moonAt(time: number, down: number, observer: Observer): Moon | null {
  if (down <= 0) return null;
  const { lit, isWaxing } = phaseAt(time);
  const up = lit > THINNEST ? moonUpAt(time, observer) : null;
  if (!up) return null;
  const sinceOrUntil = Math.min(time - up.rise, up.set - time) / HOUR_MS;
  return {
    way: (time - up.rise) / (up.set - up.rise),
    lit,
    isWaxing,
    clear:
      within(sinceOrUntil / COMES_OUT) *
      within(down / COMES_OUT) *
      within((lit - THINNEST) / FAINT),
  };
}

/**
 * How much the light comes from the side of the sun, from 0 to 1. None of it at night, when the sun goes from where it
 * went down to where it comes up. Until it is dusk and from dawn on, it is all of it.
 */
export const fromSunOf = ({ from, part }: Hour) => (from === 'night' ? part : 1);

/**
 * What the sky of a home looks like, by its clock, without the weather. It is decoration: where the home is, is known
 * roughly or not at all.
 */
export function hourAt(time: number, timeZone: string, observer: Observer = MIDDLE_OF_JAPAN): Hour {
  const offset = knowsZone(timeZone) ? offsetIn(timeZone)(time) : USUAL_OFFSET_MS;
  // As if the clock of the home were that of UTC.
  const local = time + offset;
  const midnight = Math.floor(local / DAY_MS) * DAY_MS;
  const hour = (local - midnight) / HOUR_MS;
  const dayOfYear = (midnight - Date.UTC(new Date(midnight).getUTCFullYear(), 0, 0)) / DAY_MS;

  const { rise, set } = daylight(dayOfYear, observer);
  const isMorning = hour < (rise + set) / 2;
  // Hours for which the sun has been up, or still will be. Negative at night.
  const up = isMorning ? hour - rise : set - hour;
  const isDay = up >= 0;
  return {
    ...phasesAt(up, isMorning ? MORNING : EVENING),
    isDay,
    sun: isDay ? (hour - rise) / (set - rise) : isMorning ? 0 : 1,
    // As if the clock were that of Japan, like the sun. Elsewhere, a full moon would be up by day otherwise.
    moon: moonAt(local - USUAL_OFFSET_MS, -up, observer),
    // From 0.7 hours after sunset on, for 1.2 hours.
    stars: within((-up - 0.7) / 1.2),
  };
}
