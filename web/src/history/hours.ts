import type { EnergyItem } from '../api/client';
import { limitsOf } from '../energy/power';
import { dateIn, formatMinute, knowsZone, offsetIn, tight, withUnit } from '../format';

const HOUR_MS = 3_600_000;

/** An hour of a day by the clock at the home. */
export interface Hour {
  /** When it begins: 「13時」. This alone tells it from the others of the day. */
  readonly from: string;
  /** And when it ends: 「14時」, or 「24時」. */
  readonly to: string;
  /** From 0 to 23. `null` for one that comes again or begins within an hour, or if the time zone is unknown here. */
  readonly clock: number | null;
}

/** 0時, 1時, … One that comes twice, because the clocks go back, says so. */
export function hourNames(starts: readonly (number | string)[], timeZone: string): string[] {
  const times = starts.map((start) => formatMinute(start, timeZone));
  // They are not those of the home, and marked as such.
  if (!knowsZone(timeZone)) return times;
  return times.map((time, index) => {
    const name = shortTime(time);
    return times.indexOf(time) < index ? `${name}（${withUnit(2, '回目')}）` : name;
  });
}

/** 「13時」. Where the clocks change by half an hour, one also begins in the middle of an hour: 「1:30」. */
const shortTime = (time: string) =>
  time.endsWith(':00') ? tight(Number.parseInt(time, 10), '時') : time;

/** Hours that follow each other, from their starts and the end of the last one. */
function hoursFrom(starts: readonly number[], end: number, timeZone: string): Hour[] {
  const names = hourNames(starts, timeZone);
  const isKnown = knowsZone(timeZone);
  const endName = (start: number) => {
    const time = formatMinute(end, timeZone);
    if (!isKnown) return time;
    return dateIn(end, timeZone) === dateIn(start, timeZone) ? shortTime(time) : tight(24, '時');
  };
  return starts.map((start, index) => {
    const [from = '', next] = [names[index], names[index + 1]];
    const isFull = isKnown && from.endsWith('時');
    return {
      from,
      to: next ?? endName(start),
      clock: isFull ? Number.parseInt(from, 10) : null,
    };
  });
}

/** The hours of some items. */
export function hoursOfItems(items: readonly EnergyItem[], timeZone: string): Hour[] {
  const limits = items.map(limitsOf);
  return hoursFrom(
    limits.map(({ start }) => start),
    limits.at(-1)?.end ?? 0,
    timeZone,
  );
}

/**
 * All hours of a day, of which the server only gives those that have begun. The others are cut in the same way: at
 * each full hour of the clock. `next` is the day after it.
 */
export function hoursOfDay(items: readonly EnergyItem[], next: string, timeZone: string): Hour[] {
  const limits = items.map(limitsOf);
  const starts = limits.map(({ start }) => start);
  const [first] = starts;
  let end = limits.at(-1)?.end;
  if (first === undefined || end === undefined) return [];
  const offsetAt = offsetIn(timeZone);
  const isOver = (time: number) =>
    // Without the time zone, nobody knows here how long the day is. Nearly all have 24 hours.
    knowsZone(timeZone) ? dateIn(time, timeZone) >= next : time >= first + 24 * HOUR_MS;
  while (!isOver(end)) {
    starts.push(end);
    end += HOUR_MS - ((end + offsetAt(end)) % HOUR_MS);
  }
  return hoursFrom(starts, end, timeZone);
}
