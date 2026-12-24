import type { EnergyItem, Power, Summary } from '../api/client';
import { DOUBTS, type Doubt, doubtsOf } from '../energy/doubts';
import { firstMeasured, isAveraged, limitsOf, TOLERANCE_MS, timeAt } from '../energy/power';
import { dateIn, formatDay, formatFullDay, formatMinute, partsOf } from '../format';
import { KINDS, type Period } from './period';

export function hasEnergy(item: EnergyItem): boolean {
  const { pv_wh, house_wh, bought_wh, sold_wh, charged_wh, discharged_wh } = item;
  return [pv_wh, house_wh, bought_wh, sold_wh, charged_wh, discharged_wh].some(
    (value) => value !== null,
  );
}

/** 「12月23日（水） 23:10」. With the year if that is another one than that of the period. */
export function momentText(time: number, timeZone: string, period: Period): string {
  const date = dateIn(time, timeZone);
  const isSameYear = partsOf(date).year === partsOf(period.date).year;
  return `${isSameYear ? formatDay(date) : formatFullDay(date)} ${formatMinute(time, timeZone)}`;
}

/** 「11:59」 for a time within the day that is shown, and otherwise with its date. */
export function shortMomentText(time: number, timeZone: string, period: Period): string {
  const isOfDay = period.kind === 'day' && dateIn(time, timeZone) === period.date;
  return isOfDay ? formatMinute(time, timeZone) : momentText(time, timeZone, period);
}

/**
 * The time up to which there is energy, or could have been when the answer came, at `asked`. Without a
 * connection, the present is later than that, but this does not say that nothing was measured since.
 */
function endOf(item: EnergyItem, asked: number): number {
  return Math.min(limitsOf(item).end, asked);
}

/** Whether nothing is known of the last part of an item, as far as that was over. */
function lacksEnd(item: EnergyItem, asked: number): boolean {
  return endOf(item, asked) - Date.parse(item.energy_until ?? '') > TOLERANCE_MS;
}

interface Context {
  readonly period: Period;
  /** Tells when the first reading was. */
  readonly power: Power | null;
  readonly timeZone: string;
  /** When the totals were fetched. */
  readonly asked: number;
}

/** What one has to know to read the totals of a period right. Mostly nothing. */
export function notesOn({ energy, is_partial }: Summary, context: Context): string[] {
  const { period, power, timeZone, asked } = context;
  if (!hasEnergy(energy)) return [];
  const { self } = KINDS[period.kind];
  const { start } = limitsOf(energy);
  const notes: string[] = [];

  if (energy.gap_from !== null) {
    const from = Date.parse(energy.gap_from);
    if (start - from > TOLERANCE_MS) {
      const text = momentText(from, timeZone, period);
      notes.push(
        `測定が途切れていたため、${text} から${self}の最初の測定までの分をすべて含みます。`,
      );
    }
  } else {
    // Nothing is known from before the first reading: the home or its device was new.
    const index = power && firstMeasured(power);
    const first = power && index !== null ? timeAt(power, index) : start;
    if (power && first - start > TOLERANCE_MS) {
      const text = shortMomentText(first, timeZone, period);
      const about = isAveraged(power) ? 'ごろ' : '';
      notes.push(`${text} ${about}に測定を始めたため、それより前の分は含みません。`);
    }
  }

  if (lacksEnd(energy, asked)) {
    const text = momentText(Date.parse(energy.energy_until ?? ''), timeZone, period);
    notes.push(`測定が途切れたため、${text} より後の分は含みません。`);
  }
  notes.push(...doubtsOf(energy).map((doubt) => DOUBTS[doubt]));
  if (is_partial) {
    notes.push('測定が途切れた時間があります。途切れている間の残量と電力の変化は分かりません。');
  }
  return notes;
}

/** What is special about a row of the table. */
export type Mark = 'includes_gap' | 'lacks_start' | 'lacks_end' | Doubt;

export const MARKS: Record<Mark, string> = {
  includes_gap: '測定が途切れていた間の分を含みます。',
  lacks_start: '途中から測定を始めたため、それより前の分は含みません。',
  lacks_end: '測定が途切れたため、その後の分は含みません。',
  ...DOUBTS,
};

/**
 * What is special about each item, as of the time at which they were fetched. A gap within one changes
 * nothing, since the energy is the difference of counters. Only one at its limits moves energy from one
 * item to a later one.
 */
export function marksOf(items: readonly EnergyItem[], asked: number): readonly (readonly Mark[])[] {
  return items.map((item, index) => {
    if (!hasEnergy(item)) return [];
    const marks: Mark[] = [];
    const { start } = limitsOf(item);
    if (item.gap_from !== null) {
      if (start - Date.parse(item.gap_from) > TOLERANCE_MS) marks.push('includes_gap');
    } else if (!item.device_replaced) {
      // Without a gap, nothing is known from before: these are the first readings of all.
      const previous = items[index - 1];
      const missing = endOf(item, asked) - start - item.samples * 60_000;
      if (previous && !hasEnergy(previous) && missing > TOLERANCE_MS) marks.push('lacks_start');
    }
    if (lacksEnd(item, asked)) marks.push('lacks_end');
    return [...marks, ...doubtsOf(item)];
  });
}
