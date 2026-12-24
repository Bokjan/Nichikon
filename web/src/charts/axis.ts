import { dateIn, zonedFormat } from '../format';

export interface Tick {
  /** Minutes since the start of the axis. */
  readonly at: number;
  readonly label: string;
}

const MINUTE_MS = 60_000;

/**
 * The hours of a day to write on its time axis: 0時, 6時, … 24時.
 *
 * The axis shows the time that has really passed. On a day on which the clocks change, that is 23 or
 * 25 hours, and 6時 is an hour earlier or later on it.
 */
export function dayTicks(start: number, end: number, timeZone: string, everyHours: number): Tick[] {
  const { format, isKnown } = zonedFormat('en', timeZone, {
    hour: 'numeric',
    minute: 'numeric',
    hourCycle: 'h23',
  });
  const length = (end - start) / MINUTE_MS;
  // This browser does not know the time zone. The day is right, but its hours would be wrong.
  if (!isKnown) return [0, length].map((at) => ({ at, label: '' }));
  const ticks: Tick[] = [];
  let last = -1;
  // Clocks are changed by an hour or, on Lord Howe Island, by half of it.
  for (let time = start; time < end; time += 30 * MINUTE_MS) {
    const parts = format.formatToParts(time);
    const [hour, minute] = ['hour', 'minute'].map((type) =>
      Number(parts.find((part) => part.type === type)?.value),
    ) as [number, number];
    // An hour that comes twice is written once.
    if (minute !== 0 || hour % everyHours !== 0 || hour <= last) continue;
    ticks.push({ at: (time - start) / MINUTE_MS, label: `${hour}時` });
    last = hour;
  }
  return [...ticks, { at: length, label: '24時' }];
}

/**
 * Where the days begin on an axis of several days, in minutes since its start, and where the last one
 * ends.
 *
 * A day on which the clocks change is as much longer or shorter as it really is. A browser that does
 * not know the time zone makes them all equal, which is wrong by an hour at most, and only then.
 */
export function dayStarts(start: number, end: number, timeZone: string, days: number): number[] {
  const length = (end - start) / MINUTE_MS;
  const starts = [0];
  if (!zonedFormat('en', timeZone, {}).isKnown) {
    for (let day = 1; day < days; day++) starts.push((length * day) / days);
    return [...starts, length];
  }
  let date = dateIn(start, timeZone);
  for (let time = start; time < end; time += 30 * MINUTE_MS) {
    const next = dateIn(time, timeZone);
    // Later dates only. Where midnight comes twice, the day before does not begin again.
    if (next <= date) continue;
    starts.push((time - start) / MINUTE_MS);
    date = next;
  }
  return [...starts, length];
}

export interface Scale {
  /** 0 if there is none. Below 0, the numbers are written without a sign. */
  readonly min?: number;
  readonly max: number;
  readonly interval: number;
}

const INTERVALS_KW = [0.5, 1, 2, 5, 10, 20, 50];

/** An axis from 0 to at least 1 kW, with at most four lines above 0. */
export function powerScale(series: readonly (readonly (number | null)[])[]): Scale {
  let most = 1;
  for (const values of series) {
    for (const value of values) most = Math.max(most, (value ?? 0) / 1000);
  }
  const interval = INTERVALS_KW.find((interval) => most / interval <= 4) ?? 100;
  return { interval, max: Math.ceil(most / interval) * interval };
}

/**
 * An axis for something that goes both ways, with 0 in between and at most five lines besides. There
 * is always something of both sides, so that one sees that nothing went the other way.
 */
export function signedPowerScale(values: readonly (number | null)[]): Scale & { min: number } {
  let [least, most] = [0, 0];
  for (const value of values) {
    least = Math.min(least, (value ?? 0) / 1000);
    most = Math.max(most, (value ?? 0) / 1000);
  }
  const steps = (value: number, interval: number) => Math.max(Math.ceil(value / interval), 1);
  const fits = (interval: number) => steps(most, interval) + steps(-least, interval) <= 5;
  const interval = INTERVALS_KW.find(fits) ?? 100;
  return {
    interval,
    min: -steps(-least, interval) * interval,
    max: steps(most, interval) * interval,
  };
}

export const PERCENT_SCALE: Scale = { max: 100, interval: 50 };
