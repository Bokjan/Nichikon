import type { EnergyItem } from '../../api/client';
import { addDays, formatDay, formatEnergy, tight, withUnit } from '../../format';
import { JOINER } from '../../noBreak';
import { MARKS } from '../notes';
import { averageOf } from './average';
import { isNothing, meanOf } from './heat';
import { HOURS, type Hour } from './knownHours';

type Of = (item: EnergyItem) => number | null;

const inKwh = (value: number | null) => withUnit(formatEnergy(value), 'kWh');

/** 「19時～20時」 */
export const hourText = (hour: number) =>
  `${tight(hour, '時')}${JOINER}～${JOINER}${tight(hour + 1, '時')}`;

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
    const mean = meanOf(place, of);
    const note = `時計を戻した日のため、この時刻は ${withUnit(2, '回')}ありました。その平均です。`;
    return { value: mean === null ? null : inKwh(mean), notes: [mean === null ? UNKNOWN : note] };
  }
  const value = of(hour.item);
  if (value === null) return { value: null, notes: [UNKNOWN] };
  const notes = hour.known === 'open' ? ['まだ途中です。'] : hour.marks.map((mark) => MARKS[mark]);
  return { value: inKwh(value), notes };
}

const UNKNOWN = '測定値がありません。';

/**
 * What the colours show, in words: when there usually is the most, and when there was the most of all. Empty if
 * there was nothing.
 */
export function heatText(
  from: string,
  places: readonly (readonly Hour[])[],
  of: Of,
  name: string,
): string {
  let [cell, most] = [-1, 0];
  places.forEach((place, index) => {
    const value = meanOf(place, of) ?? 0;
    if (value > most) [cell, most] = [index, value];
  });
  if (cell === -1 || isNothing(most)) return '';
  const usual = averageOf(places, of, () => true).values.map((value) => value ?? 0);
  const highest = Math.max(...usual);
  const mostly = isNothing(highest)
    ? ''
    : `平均すると ${hourText(usual.indexOf(highest))}が最も多く、${withUnit(1, '時間')}に ${inKwh(highest)}です。`;
  return `${mostly}${name}が最も多かった時間は、${cellText(from, cell)}の ${inKwh(most)}です。`;
}
