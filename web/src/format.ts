import { JOINER, SPACE } from './noBreak';

/** Stands for a value that is not known. */
export const NONE = '－';

/** In hundredths of a kW, as shown. What is 0 here counts as nothing everywhere on the screen. */
function hundredths(watts: number): number {
  return Math.round(Math.abs(watts) / 10);
}

/** Whether power is shown as something else than 0.00 kW. */
export function isFlowing(watts: number | null): watts is number {
  return watts !== null && hundredths(watts) > 0;
}

/** In kW with two decimals. The direction is said in words, so there is no sign. */
export function formatPower(watts: number | null): string {
  return watts === null ? NONE : (hundredths(watts) / 100).toFixed(2);
}

/** What the house uses is calculated, and can be negative by a few watts. That means nothing. */
export function usedPower(watts: number | null): number | null {
  return watts === null ? null : Math.max(watts, 0);
}

/**
 * In kWh with one decimal. What the house has used is calculated, and can be negative by a few Wh.
 */
export function formatEnergy(wattHours: number | null): string {
  return wattHours === null ? NONE : (Math.round(Math.max(wattHours, 0) / 100) / 10).toFixed(1);
}

export function formatPercent(percent: number | null): string {
  return percent === null ? NONE : String(Math.round(percent));
}

/**
 * A number, a time or a date with what belongs to it: 「1 分」, 「12:04 から」. The space keeps both on one
 * line. In the text of a component, `&nbsp;` does the same.
 */
export function withUnit(number: string | number, unit: string): string {
  return number === NONE ? NONE : `${number}${SPACE}${unit}`;
}

/** The same without a space: 「12月」. Safari would also end a line between those two. */
export function tight(number: number, unit: string): string {
  return `${number}${JOINER}${unit}`;
}

/**
 * Formats moments in the time zone of the home, wherever the user is. In UTC, and marked as such, if
 * this browser does not know the time zone.
 */
function formatIn(
  timeZone: string,
  options: Intl.DateTimeFormatOptions,
): (time: number | string) => string {
  const { format, isKnown } = zonedFormat('ja-JP', timeZone, options);
  return (time) => `${format.format(new Date(time))}${isKnown ? '' : ' UTC'}`;
}

export function zonedFormat(locale: string, timeZone: string, options: Intl.DateTimeFormatOptions) {
  try {
    return { format: new Intl.DateTimeFormat(locale, { ...options, timeZone }), isKnown: true };
  } catch {
    // The server does the same with one that it does not know.
    const format = new Intl.DateTimeFormat(locale, { ...options, timeZone: 'UTC' });
    return { format, isKnown: false };
  }
}

/** 12:04:05 */
export function formatTime(time: number | string, timeZone: string): string {
  return formatIn(timeZone, { timeStyle: 'medium' })(time);
}

/** 12:04 */
export function formatMinute(time: number | string, timeZone: string): string {
  return formatIn(timeZone, { timeStyle: 'short' })(time);
}

/** A date as the API writes it: 2026-12-24 */
export function dateIn(time: number | string, timeZone: string): string {
  const { format } = zonedFormat('en', timeZone, {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  });
  const parts = new Map(
    format.formatToParts(new Date(time)).map(({ type, value }) => [type, value]),
  );
  return `${parts.get('year')}-${parts.get('month')}-${parts.get('day')}`;
}

/** By how much the clocks at the home are ahead of UTC at some time, in milliseconds. */
export function offsetIn(timeZone: string): (time: number) => number {
  const { format } = zonedFormat('en', timeZone, {
    ...{ year: 'numeric', month: 'numeric', day: 'numeric' },
    ...{ hour: 'numeric', minute: 'numeric', hourCycle: 'h23' },
  });
  return (time) => {
    const at = new Map(format.formatToParts(time).map(({ type, value }) => [type, Number(value)]));
    const [year = 0, month = 1, day, hour, minute] = (
      ['year', 'month', 'day', 'hour', 'minute'] as const
    ).map((type) => at.get(type));
    return Date.UTC(year, month - 1, day, hour, minute) - time;
  };
}

/** When a date begins at the home. Where the clocks are changed at midnight, within an hour of that. */
export function startOf(date: string, timeZone: string): number {
  const ahead = offsetIn(timeZone);
  const midnight = Date.parse(`${date}T00:00:00Z`);
  // The clocks can have been changed between the first guess and the right time.
  return midnight - ahead(midnight - ahead(midnight));
}

/** Whether this browser can tell what time it is at the home. */
export function knowsZone(timeZone: string): boolean {
  return zonedFormat('en', timeZone, {}).isKnown;
}

/** The date that is some days after another one. */
export function addDays(date: string, days: number): string {
  const time = new Date(`${date}T00:00:00Z`);
  time.setUTCDate(time.getUTCDate() + days);
  return time.toISOString().slice(0, 10);
}

/**
 * The date that is some months after another one. The day of the month stays the same, or becomes the
 * last one of a month that is shorter.
 */
export function addMonths(date: string, months: number): string {
  const { year, month, day } = partsOf(date);
  const index = year * 12 + month - 1 + months;
  const [newYear, newMonth] = [Math.floor(index / 12), (index % 12) + 1];
  const last = new Date(Date.UTC(newYear, newMonth, 0)).getUTCDate();
  const two = (number: number) => String(number).padStart(2, '0');
  return `${newYear}-${two(newMonth)}-${two(Math.min(day, last))}`;
}

const WEEKDAYS = '日月火水木金土';

/** The parts of a date. The weekday counts from Sunday, which is 0. */
export function partsOf(date: string) {
  const [year = 0, month = 0, day = 0] = date.split('-').map(Number);
  const weekday = new Date(`${date}T00:00:00Z`).getUTCDay();
  return { year, month, day, weekday, weekdayName: WEEKDAYS[weekday] ?? '' };
}

/** 12月24日（木） */
export function formatDay(date: string): string {
  const { month, day, weekdayName } = partsOf(date);
  return `${tight(month, '月')}${tight(day, '日')}（${weekdayName}）`;
}

/** 2026年12月24日（木） */
export function formatFullDay(date: string): string {
  return `${tight(partsOf(date).year, '年')}${formatDay(date)}`;
}

/** 2026年12月 */
export function formatMonth(date: string): string {
  const { year, month } = partsOf(date);
  return `${tight(year, '年')}${tight(month, '月')}`;
}

/** 12:04, or with the date if that is not today: 12月23日 21:04 */
export function formatMoment(time: number | string, timeZone: string, now: number): string {
  const date = dateIn(time, timeZone);
  if (date === dateIn(now, timeZone)) return formatMinute(time, timeZone);
  const { month, day } = partsOf(date);
  return `${tight(month, '月')}${tight(day, '日')} ${formatMinute(time, timeZone)}`;
}

/** 「alice さん」 */
export const person = (username: string) => withUnit(username, 'さん');

/** For what belongs to no home, such as the end of an invitation. */
export const browserZone = () => new Intl.DateTimeFormat().resolvedOptions().timeZone;
