import type { EnergyItem, Power } from '../api/client';
import { DOUBTS, doubtsOf } from '../energy/doubts';
import {
  describePower,
  firstMeasured,
  limitsOf,
  stepText,
  TOLERANCE_MS,
  timeAt,
} from '../energy/power';
import { addDays, dateIn, formatMinute, formatMoment, sideBySide, withUnit } from '../format';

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
      notes.push(
        `測定が途切れていたため、${withUnit(text, 'から')}今日の最初の測定までの分もすべて含まれています。`,
      );
    }
  } else if (first !== null && first - start > TOLERANCE_MS) {
    notes.push(
      `今日は${withUnit(formatMinute(first, timeZone), 'に')}測定を始めたため、それより前の分は含まれていません。`,
    );
  }
  return [...notes, ...doubtsOf(energy).map((doubt) => DOUBTS[doubt])];
}

/** 「昨日 23:10」, or the date if it is longer ago. */
function pastText(time: number, today: number, timeZone: string): string {
  const date = dateIn(time, timeZone);
  const isYesterday = date === addDays(dateIn(today, timeZone), -1);
  return isYesterday
    ? sideBySide('昨日', formatMinute(time, timeZone))
    : formatMoment(time, timeZone, today);
}

/** The curves in words, for those who cannot see them. */
export function describeCurves(power: Power, timeZone: string): string {
  const timeOf = (index: number) => stepText(power, index, timeZone);
  return describePower(power, timeOf) ?? '今日の測定値はまだありません。';
}
