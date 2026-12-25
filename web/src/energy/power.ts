import type { Power } from '../api/client';
import type { Span } from '../charts/span';
import {
  dateIn,
  formatDay,
  formatMinute,
  formatPower,
  partsOf,
  sideBySide,
  withUnit,
} from '../format';

const MINUTE_MS = 60_000;

/** The limits of a period in milliseconds. They come from the server, which knows the time zone. */
export function limitsOf({ start, end }: Pick<Power, 'start' | 'end'>) {
  return { start: Date.parse(start), end: Date.parse(end) };
}

/** So much time without a reading does not change anything visibly. The server thinks the same. */
export const TOLERANCE_MS = 3 * MINUTE_MS;

function isMeasured(power: Power, index: number): boolean {
  const series = [power.pv_power_w, power.house_power_w, power.soc_percent];
  return series.some((values) => typeof values[index] === 'number');
}

/** When a step begins. */
export function timeAt(power: Power, index: number): number {
  return Date.parse(power.start) + index * power.step_s * 1000;
}

/** Whether the steps are longer than a minute. The values then stand for all of their time. */
export function isAveraged(power: Power): boolean {
  return power.step_s > 60;
}

/** The time of a step: 12:04 for a minute, or 12:00～12:15. */
export function stepText(power: Power, index: number, timeZone: string, withDate = false): string {
  const start = timeAt(power, index);
  const [from, to] = [start, timeAt(power, index + 1)].map((time) => formatMinute(time, timeZone));
  const text = isAveraged(power) ? `${from}～${to}` : `${from}`;
  return withDate ? `${formatDay(dateIn(start, timeZone))} ${text}` : text;
}

/**
 * A part of a time axis that begins at `start`, in words: 11:20～13:05, or with its days,
 * 22日（火） 11:20～13:05. The month is left out, since these are always beside the name of the period.
 */
export function spanText(span: Span, start: number, timeZone: string, withDays = false): string {
  const [from, to] = [span.from, span.to].map((at) => start + Math.round(at) * MINUTE_MS) as [
    number,
    number,
  ];
  const day = (time: number) => {
    const { day, weekdayName } = partsOf(dateIn(time, timeZone));
    return `${withUnit(day, '日')}（${weekdayName}）`;
  };
  // A day ends at 24:00, and not at 0:00 of the next one.
  const isMidnight = dateIn(to, timeZone) !== dateIn(to - 1, timeZone);
  const end = isMidnight ? '24:00' : formatMinute(to, timeZone);
  if (!withDays) return `${formatMinute(from, timeZone)}～${end}`;
  const [first, last] = [day(from), day(to - 1)];
  return `${first} ${formatMinute(from, timeZone)}～${last === first ? '' : `${last} `}${end}`;
}

/** The longest text that {@link spanText} can give. */
export function longestSpanText(withDays = false): string {
  const moment = withDays ? sideBySide(`${withUnit(28, '日')}（月）`, '00:00') : '00:00';
  return `${moment}～${moment}`;
}

/** Index of the first step at which anything that is drawn was measured. */
export function firstMeasured(power: Power): number | null {
  const index = power.pv_power_w.findIndex((_, index) => isMeasured(power, index));
  return index === -1 ? null : index;
}

/** Index of the last one. The present minute has often not arrived yet. */
export function lastMeasured(power: Power): number | null {
  for (let index = power.pv_power_w.length - 1; index >= 0; index--) {
    if (isMeasured(power, index)) return index;
  }
  return null;
}

/**
 * Curves in words, for those who cannot see them. `null` if there are none.
 *
 * `timeOf` says when a step was.
 */
export function describePower(power: Power, timeOf: (index: number) => string): string | null {
  const [first, last] = [firstMeasured(power), lastMeasured(power)];
  if (first === null || last === null) return null;
  const highest = (name: string, values: readonly (number | null)[]) => {
    const most = highestOf(values);
    if (most === null) return '';
    return `${name}は最大${withUnit(formatPower(most), 'kW')}（${timeOf(values.indexOf(most))}）。`;
  };
  const inPercent = (charge: number) => withUnit(charge, '%');
  const charges = power.soc_percent.filter((value) => value !== null);
  return [
    `${withUnit(timeOf(first), 'から')}${withUnit(timeOf(last), 'まで')}の推移。`,
    highest('発電', power.pv_power_max_w),
    highest('消費', power.house_power_max_w),
    charges.length > 0 &&
      `残量は${withUnit(inPercent(Math.min(...charges)), 'から')}${withUnit(inPercent(Math.max(...charges)), 'の間')}。`,
    hasGap(power, first, last) && '測定が途切れた時間があります。',
  ]
    .filter(Boolean)
    .join('');
}

export function highestOf(values: readonly (number | null)[]): number | null {
  return values.reduce(
    (most, value) => (value !== null && value > (most ?? -1) ? value : most),
    null,
  );
}

/** Single minutes are lost now and then, and nobody could see that in the curves. */
const SHORTEST_GAP_MS = 10 * MINUTE_MS;

function hasGap(power: Power, first: number, last: number): boolean {
  let missing = 0;
  for (let index = first; index <= last; index++) {
    missing = isMeasured(power, index) ? 0 : missing + 1;
    if (missing * power.step_s * 1000 >= SHORTEST_GAP_MS) return true;
  }
  return false;
}
