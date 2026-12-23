import type { EnergyItem, Power } from '../api/client';
import {
  addDays,
  dateIn,
  formatMinute,
  formatMoment,
  formatPercent,
  formatPower,
  usedPower,
  withUnit,
} from '../format';

const MINUTE_MS = 60_000;

/** The limits of a day in milliseconds. They come from the server, which knows the time zone. */
export function limitsOf({ start, end }: Pick<Power, 'start' | 'end'>) {
  return { start: Date.parse(start), end: Date.parse(end) };
}

/**
 * The part of the consumption that was not bought, in percent. `null` if it is unknown or if nothing
 * was used.
 */
export function selfSufficiency({
  house_wh,
  bought_wh,
}: Pick<EnergyItem, 'house_wh' | 'bought_wh'>): number | null {
  if (house_wh === null || bought_wh === null || house_wh <= 0) return null;
  // More is bought than used if the battery is charged from the grid.
  return Math.max((house_wh - bought_wh) / house_wh, 0) * 100;
}

/** So much time without a reading at the start of the day does not change the totals visibly. */
const TOLERANCE_MS = 3 * MINUTE_MS;

/**
 * What one has to know to read the totals right. Mostly nothing. The curves of the same day tell
 * when the first reading was, but may be missing.
 */
export function notesOn(energy: EnergyItem, power: Power | null, timeZone: string): string[] {
  const { start } = limitsOf(energy);
  const notes: string[] = [];
  const isKnown = [energy.pv_wh, energy.house_wh, energy.bought_wh, energy.sold_wh].some(
    (value) => value !== null,
  );
  if (!isKnown) return [];
  const index = power && firstMeasured(power);
  const first = power && index !== null ? timeAt(power, index) : null;
  if (energy.gap_from !== null) {
    const from = Date.parse(energy.gap_from);
    if (start - from > TOLERANCE_MS) {
      const text = pastText(from, start, timeZone);
      notes.push(`測定が途切れていたため、${text} から今日の最初の測定までの分をすべて含みます。`);
    }
  } else if (first !== null && first - start > TOLERANCE_MS) {
    notes.push(
      `今日は ${formatMinute(first, timeZone)} に測定を始めたため、それより前の分は含みません。`,
    );
  }
  if (energy.resets > 0 || energy.implausible > 0) {
    notes.push('正しく読み取れなかった値があるため、実際より少ないことがあります。');
  }
  return notes;
}

/** 「昨日 23:10」, or the date if it is longer ago. */
function pastText(time: number, today: number, timeZone: string): string {
  const date = dateIn(time, timeZone);
  const isYesterday = date === addDays(dateIn(today, timeZone), -1);
  return isYesterday ? `昨日 ${formatMinute(time, timeZone)}` : formatMoment(time, timeZone, today);
}

function isMeasured(power: Power, index: number): boolean {
  const series = [power.pv_power_w, power.house_power_w, power.soc_percent];
  return series.some((values) => typeof values[index] === 'number');
}

/** When a step begins. */
function timeAt(power: Power, index: number): number {
  return Date.parse(power.start) + index * power.step_s * 1000;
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

/** The curves in words, for those who cannot see them. */
export function describeCurves(power: Power, timeZone: string): string {
  const [first, last] = [firstMeasured(power), lastMeasured(power)];
  if (first === null || last === null) return '今日の測定値はまだありません。';
  const timeOf = (index: number) => formatMinute(timeAt(power, index), timeZone);
  const highest = (name: string, values: readonly (number | null)[]) => {
    const most = maximum(values);
    if (most === null) return '';
    return `${name}は最大 ${formatPower(most)} kW（${timeOf(values.indexOf(most))}）。`;
  };
  const charges = power.soc_percent.filter((value) => value !== null);
  return [
    `${timeOf(first)} から ${timeOf(last)} までの推移。`,
    highest('発電', power.pv_power_w),
    highest('消費', power.house_power_w),
    charges.length > 0 &&
      `残量は ${charges.reduce((a, b) => Math.min(a, b))} % から ${maximum(charges)} % の間。`,
    hasGap(power, first, last) && '測定が途切れた時間があります。',
  ]
    .filter(Boolean)
    .join('');
}

function maximum(values: readonly (number | null)[]): number | null {
  return values.reduce(
    (most, value) => (value !== null && value > (most ?? -1) ? value : most),
    null,
  );
}

/** Single readings are lost now and then, and nobody could see that in the curves. */
const SHORTEST_GAP_MS = 10 * MINUTE_MS;

function hasGap(power: Power, first: number, last: number): boolean {
  let missing = 0;
  for (let index = first; index <= last; index++) {
    missing = isMeasured(power, index) ? 0 : missing + 1;
    if (missing * power.step_s * 1000 >= SHORTEST_GAP_MS) return true;
  }
  return false;
}

export interface Values {
  readonly time: string;
  readonly solar: string;
  readonly house: string;
  readonly charge: string;
}

/** What was measured at one step, in words. */
export function valuesAt(power: Power, index: number, timeZone: string): Values {
  const at = (values: readonly (number | null)[]) => values[index] ?? null;
  return {
    time: formatMinute(timeAt(power, index), timeZone),
    solar: withUnit(formatPower(at(power.pv_power_w)), 'kW'),
    house: withUnit(formatPower(usedPower(at(power.house_power_w))), 'kW'),
    charge: withUnit(formatPercent(at(power.soc_percent)), '%'),
  };
}
