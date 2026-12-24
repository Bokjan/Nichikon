import type { EnergyItem, Power, Summary } from '../api/client';
import { DOUBTS, type Doubt, doubtsOf, SHORT_DOUBTS } from '../energy/doubts';
import { firstMeasured, isAveraged, limitsOf, TOLERANCE_MS, timeAt } from '../energy/power';
import { dateIn, formatDay, formatFullDay, formatMinute, partsOf, withUnit } from '../format';
import { KINDS, type Period } from './period';

const MINUTE_MS = 60_000;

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
  /** Tells when the first reading was, but not of a month or more. */
  readonly power: Power | null;
  /** The first day of the home with data, `null` as long as that is not known. */
  readonly firstDay: string | null;
  readonly timeZone: string;
  /** When the totals were fetched. */
  readonly asked: number;
  /** On which days, or in which months or years something was: 「3日、5日」. `null` if that is not known. */
  readonly when?: (mark: Doubt) => string | null;
}

/** What one has to know to read the totals of a period right. Mostly nothing. */
export function notesOn(summary: Summary, context: Context): string[] {
  const { energy, is_partial } = summary;
  const { period, timeZone, asked } = context;
  if (!hasEnergy(energy)) return [];
  const { self, hasPower } = KINDS[period.kind];
  const { start } = limitsOf(energy);
  const notes: string[] = [];

  if (energy.gap_from !== null) {
    const from = Date.parse(energy.gap_from);
    if (start - from > TOLERANCE_MS) {
      const text = momentText(from, timeZone, period);
      notes.push(
        `測定が途切れていたため、${withUnit(text, 'から')}${self}の最初の測定までの分もすべて含まれています。`,
      );
    }
  } else {
    // Nothing is known from before the first reading: the home or its device was new.
    const text = beginning(summary, context);
    if (text) notes.push(`${text}に測定を始めたため、それより前の分は含まれていません。`);
  }

  if (lacksEnd(energy, asked)) {
    const text = momentText(Date.parse(energy.energy_until ?? ''), timeZone, period);
    notes.push(`測定が途切れたため、${withUnit(text, 'より後')}の分は含まれていません。`);
  }
  const doubts = doubtsOf(energy);
  for (const doubt of doubts) {
    const days = context.when?.(doubt) ?? null;
    notes.push(`${days === null ? '' : `${days}に`}${DOUBTS[doubt]}`);
  }
  if (is_partial && hasPower) {
    notes.push('測定が途切れた時間があります。その間の残量と電力の変化は分かりません。');
  } else if (is_partial && !lacksEnd(energy, asked) && doubts.length === 0) {
    // Neither the charge nor the power is shown, so this is only about whether the totals are right.
    notes.push('測定が途切れた時間がありますが、その間の電力量も合計に含まれています。');
  }
  return notes;
}

/**
 * When the first reading of a home was, if some of the period was over by then. `null` for all of the time,
 * which has no other beginning than that.
 */
function beginning({ energy, expected_samples }: Summary, context: Context): string | null {
  const { period, power, firstDay, timeZone, asked } = context;
  const { start, end } = limitsOf(energy);
  if (KINDS[period.kind].hasPower) {
    const index = power && firstMeasured(power);
    if (!power || index === null) return null;
    const first = timeAt(power, index);
    if (first - start <= TOLERANCE_MS) return null;
    return withUnit(shortMomentText(first, timeZone, period), isAveraged(power) ? 'ごろ' : '');
  }
  if (period.kind === 'all' || firstDay === null) return null;
  // Readings are expected from the first one of the home on.
  const missing = Math.min(end, asked) - start - expected_samples * MINUTE_MS;
  return missing > TOLERANCE_MS ? formatDay(firstDay) : null;
}

/** What is special about a row of the table, or about a bar. */
export type Mark = 'includes_gap' | 'lacks_start' | 'lacks_end' | Doubt;

export const MARKS: Record<Mark, string> = {
  includes_gap: '測定が途切れていた間の分も含まれています。',
  lacks_start: '途中から測定を始めたため、それより前の分は含まれていません。',
  lacks_end: '測定が途切れたため、その後の分は含まれていません。',
  ...SHORT_DOUBTS,
};

/** Whether an item has energy from before its start, since nothing was measured then. */
export function includesGap(item: EnergyItem): boolean {
  const { start } = limitsOf(item);
  return item.gap_from !== null && start - Date.parse(item.gap_from) > TOLERANCE_MS;
}

/**
 * What is special about each item, as of the time at which they were fetched. A gap within one changes
 * nothing, since the energy is the difference of counters. Only one at its limits moves energy from one
 * item to a later one.
 *
 * `isNew` says that the first readings of the home are among them.
 */
export function marksOf(
  items: readonly EnergyItem[],
  asked: number,
  isNew = false,
): readonly (readonly Mark[])[] {
  const first = items.findIndex(hasEnergy);
  return items.map((item, index) => {
    if (!hasEnergy(item)) return [];
    const marks: Mark[] = [];
    if (includesGap(item)) marks.push('includes_gap');
    if (item.gap_from === null) {
      // Nothing is known from before: these are the first readings of all, or of another device. The first
      // ones can be both, if the device was replaced before the end of the same item.
      const previous = items[index - 1];
      const isAfterNothing =
        previous !== undefined && !hasEnergy(previous) && !item.device_replaced;
      const missing = endOf(item, asked) - limitsOf(item).start - item.samples * MINUTE_MS;
      const isFirst = isNew ? index === first : isAfterNothing;
      if (isFirst && missing > TOLERANCE_MS) marks.push('lacks_start');
    }
    if (lacksEnd(item, asked)) marks.push('lacks_end');
    return [...marks, ...doubtsOf(item)];
  });
}
