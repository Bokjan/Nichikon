import type { EnergyItem } from '../../api/client';
import { addDays, formatDay, formatEnergy, tight, withUnit } from '../../format';
import { JOINER } from '../../noBreak';
import { MARKS } from '../notes';
import { averageOf, highestOf } from './average';
import { isNothing, meanOf } from './heat';
import { amountOf, HOURS, type Hour } from './knownHours';

type Of = (item: EnergyItem) => number | null;

const inKwh = (value: number | null) => withUnit(formatEnergy(value), 'kWh');

const between = (from: number, to: number) =>
  `${tight(from, '時')}${JOINER}～${JOINER}${tight(to, '時')}`;

/** 「19時～20時」 */
export const hourText = (hour: number) => between(hour, hour + 1);

/** 「3時～4時と18時～20時」: those that follow each other are one time. */
export function hoursText(hours: readonly number[]): string {
  const starts = hours.filter((hour) => !hours.includes(hour - 1));
  const ends = hours.filter((hour) => !hours.includes(hour + 1));
  return starts.map((start, index) => between(start, (ends[index] ?? start) + 1)).join('と');
}

/** 「2月3日（火） 19時～20時」 of a cell, counted from the start of a period. */
export function cellText(from: string, cell: number): string {
  return `${formatDay(addDays(from, Math.floor(cell / HOURS)))} ${hourText(cell % HOURS)}`;
}

/** What is known of a cell: the amount, `null` without any, and what is to know about it. */
export function cellValue(
  place: readonly Hour[],
  of: Of,
): { value: string | null; notes: string[] } {
  const [hour, again] = place;
  if (!hour) return { value: null, notes: ['時計を進めた日のため、この時刻はありません。'] };
  if (again) {
    const twice = `時計を戻した日のため、この時刻は ${withUnit(2, '回')}あり`;
    const mean = meanOf(place, of);
    if (mean !== null) {
      const isBoth = place.every((one) => amountOf(one, of) !== null);
      const which = isBoth
        ? '表示しているのは、その平均です。'
        : `表示しているのは、量が分かる ${withUnit(1, '回分')}です。`;
      return { value: inKwh(mean), notes: [`${twice}ました。${which}`] };
    }
    const isOpen = place.some(({ known }) => known === 'open');
    return { value: null, notes: [isOpen ? OPEN : `${twice}ましたが、どちらも量が分かりません。`] };
  }
  const value = of(hour.item);
  if (value === null) return { value: null, notes: [UNKNOWN] };
  const notes = hour.known === 'open' ? [OPEN] : hour.marks.map((mark) => MARKS[mark]);
  return { value: inKwh(value), notes };
}

const UNKNOWN = '測定値がありません。';
const OPEN = 'まだ途中です。';

/** So many hours are named one by one. */
const MOST_NAMED = 3;

/**
 * What the colours show, in words: when there usually is the most, and when there was the most of all. Only what
 * the hours that are known can support: nothing of what is usual before each hour of the clock has enough days,
 * and nothing at all before there is a day's worth of them. Empty as well if there was nothing.
 */
export function heatText(
  from: string,
  places: readonly (readonly Hour[])[],
  of: Of,
  name: string,
  /** Whether there are hours of which nobody knows how much was in them. */
  hasUnknown: boolean,
): string {
  const values = places.map((place) => meanOf(place, of));
  if (values.filter((value) => value !== null).length < HOURS) return '';
  const most = values.reduce<number>((most, value) => Math.max(most, value ?? 0), 0);
  if (isNothing(most)) return '';
  // As they are shown, since that is what one can compare.
  const cells = values.flatMap((value, cell) =>
    value !== null && formatEnergy(value) === formatEnergy(most) ? [cell] : [],
  );
  const among = hasUnknown ? '量が分かる時間の中で、' : '';
  const usual = highestOf(averageOf(places, of, () => true));
  return [
    usual &&
      `平均すると ${hoursText(usual.hours)}が最も多く、${withUnit(1, '時間')}あたり ${inKwh(usual.value)}です。`,
    cells.length > MOST_NAMED
      ? `${among}${withUnit(1, '時間')}の${name}の最大は ${inKwh(most)}で、${withUnit(cells.length, '回')}ありました。`
      : `${among}${name}が最も多かったのは、${cells.map((cell) => cellText(from, cell)).join('と')}の ${inKwh(most)}です。`,
  ]
    .filter(Boolean)
    .join('');
}
