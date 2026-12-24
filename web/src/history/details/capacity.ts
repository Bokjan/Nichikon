import type { EnergyItem, Summary } from '../../api/client';
import { withUnit } from '../../format';
import { SPACE } from '../../noBreak';
import { durationText } from '../events';
import { shareText } from './split';

/** Longer times are rounded to hours. Nobody needs the minutes of a hundred of them. */
const EXACT_MINUTES = 10 * 60;

/** 「3 時間 20 分」, 「246 時間」 */
export function longText(minutes: number): string {
  return minutes < EXACT_MINUTES
    ? durationText(minutes)
    : withUnit(Math.round(minutes / 60), '時間');
}

/** How long the battery was empty, and which part of the time that was measured. `null` if that is not known. */
export function emptyTime({ empty_minutes, energy, soc_min }: Summary) {
  if (energy.samples === 0 || soc_min === null) return null;
  const percent = (empty_minutes / energy.samples) * 100;
  return {
    time: longText(empty_minutes),
    share: shareText(percent),
  };
}

/** Why there is no efficiency. Only in a period that goes on, more can still be charged. */
export function noEfficiencyText(
  reason: NonNullable<Summary['no_efficiency']>,
  isOver: boolean,
): string {
  switch (reason) {
    case 'too_little_charged':
      return `充電した量が少ないため、${isOver ? '' : 'まだ'}計算できません。残量は ${withUnit(1, '%')}${SPACE}単位でしか分からず、その影響が大きいためです。`;
    case 'disturbed':
      return '機器の交換か、積算値のリセットまたは異常があったため、計算できません。';
    case 'unknown':
      return '計算に必要な測定値がありません。';
  }
}

/** With fewer, there is no course to see. */
const LEAST_KNOWN = 3;

/** The capacity of each month or year, and where it begins and ends. `null` if too little is known. */
export function capacitiesOf(items: readonly EnergyItem[]) {
  const values = items.map((item) => item.discharge_capacity_wh);
  const known = values.flatMap((value, index) => (value === null ? [] : [index]));
  const [first, last] = [known[0], known.at(-1)];
  if (first === undefined || last === undefined || known.length < LEAST_KNOWN) return null;
  return {
    values,
    first,
    last,
    // Then, the course is not that of a single battery.
    hasOther: items.slice(first, last + 1).some((item) => item.device_replaced),
  };
}
