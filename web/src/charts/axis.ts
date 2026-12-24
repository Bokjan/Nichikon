import { dateIn, zonedFormat } from '../format';
import { lengthOf, type Span } from './span';

export interface Tick {
  /** Minutes since the start of the axis. */
  readonly at: number;
  readonly label: string;
  /** Among times of day, whether a day begins there. */
  readonly isDay?: boolean;
}

const MINUTE_MS = 60_000;

/**
 * Times of day to write on the visible part of an axis of one or more days: 0時, 6時, … 24時, or for less
 * than an hour, 11:20, 11:30.
 *
 * The axis shows the time that has really passed. On a day on which the clocks change, that is 23 or
 * 25 hours, and 6時 is an hour earlier or later on it.
 */
function timeTicks(
  start: number,
  end: number,
  timeZone: string,
  view: Span,
  everyMinutes: number,
): Tick[] {
  const { format, isKnown } = zonedFormat('en', timeZone, {
    hour: 'numeric',
    minute: 'numeric',
    hourCycle: 'h23',
  });
  const length = (end - start) / MINUTE_MS;
  // This browser does not know the time zone. The day is right, but its hours would be wrong.
  if (!isKnown) return [view.from, view.to].map((at) => ({ at, label: '' }));
  // Clocks are changed by an hour or, on Lord Howe Island, by half of it.
  const step = Math.min(everyMinutes, 30);
  const ticks: Tick[] = [];
  let last: Tick | undefined;
  // From a while before, to know whether the first hour is one that has come already.
  const from = Math.max(Math.floor((view.from - 2 * 60) / step), 0) * step;
  for (let at = from; at <= view.to && at < length; at += step) {
    const parts = format.formatToParts(start + at * MINUTE_MS);
    const [hour, minute] = ['hour', 'minute'].map((type) =>
      Number(parts.find((part) => part.type === type)?.value),
    ) as [number, number];
    if ((hour * 60 + minute) % everyMinutes !== 0) continue;
    const isWhole = everyMinutes % 60 === 0;
    const label = isWhole ? `${hour}時` : `${hour}:${String(minute).padStart(2, '0')}`;
    // Where the clocks go back, an hour comes twice. Among steps of several hours, once is enough.
    const isAgain = everyMinutes > 60 && label === last?.label && at - last.at <= 2 * 60;
    if (isAgain) continue;
    last = { at, label };
    if (at >= view.from) ticks.push(last);
  }
  const midnight = { at: length, label: everyMinutes % 60 === 0 ? '24時' : '24:00' };
  return view.to < length ? ticks : [...ticks, midnight];
}

/** How far apart the times on an axis can be, in minutes. */
const TIME_STEPS = [5, 10, 30, 60, 120, 180, 360, 720];
/** So many of them fit on a small phone. */
const MOST_STEPS = 7;

/**
 * What to write on the visible part of an axis: times that are as far apart as there is room for. Over
 * more than three days and a half, only where the days begin, without words, as in `days`.
 */
export function visibleTicks(
  start: number,
  end: number,
  timeZone: string,
  view: Span,
  days: readonly number[] = [],
): Tick[] {
  const step = TIME_STEPS.find((step) => lengthOf(view) / step <= MOST_STEPS);
  if (step !== undefined) {
    const ticks = timeTicks(start, end, timeZone, view, step);
    return ticks.map((tick) => (days.includes(tick.at) ? { ...tick, isDay: true } : tick));
  }
  return days.filter((at) => view.from <= at && at <= view.to).map((at) => ({ at, label: '' }));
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
