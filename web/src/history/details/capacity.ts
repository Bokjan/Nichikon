import type { EnergyItem, Summary } from '../../api/client';
import { energyScale, PERCENT_SCALE, type Scale } from '../../charts/axis';
import { shareText } from '../../energy/split';
import { formatEnergy, formatPercent, withUnit } from '../../format';
import { durationText } from '../events';

/** Longer times are rounded to hours. Nobody needs the minutes of a hundred of them. */
const EXACT_MINUTES = 10 * 60;

/** 「3時間20分」, 「246時間」 */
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

/**
 * How often a full battery would have delivered as much as was discharged. `null` if that is not known, and 0 if it is
 * less than half of one.
 */
export function fullCharges({
  discharged_wh,
  discharge_capacity_wh,
}: Pick<EnergyItem, 'discharged_wh' | 'discharge_capacity_wh'>): number | null {
  if (discharged_wh === null || discharge_capacity_wh === null || discharge_capacity_wh <= 0) {
    return null;
  }
  return Math.round(discharged_wh / discharge_capacity_wh);
}

/** Why there is no efficiency. Only in a period that goes on, more can still be charged. */
export function noEfficiencyText(
  reason: NonNullable<Summary['no_efficiency']>,
  isOver: boolean,
): string {
  switch (reason) {
    case 'too_little_charged':
      return `充電した量が${isOver ? '' : 'まだ'}少ないため、正確に計算できません。`;
    case 'disturbed':
      return '機器の交換か、積算値のリセットや異常があったため、計算できません。';
    case 'unknown':
      return '計算に必要な測定値がありません。';
  }
}

/** With fewer, there is no course to see. */
const LEAST_KNOWN = 3;

/** The state of health is a whole number, which can be the same for years. Then there is no course either. */
export function healthCourseOf(items: readonly EnergyItem[]) {
  const course = courseOf(items, (item) => item.health_last);
  const known = new Set(course?.values.filter((value) => value !== null));
  return known.size > 1 ? course : null;
}

/** The capacity of each month or year. */
export const capacityCourseOf = (items: readonly EnergyItem[]) =>
  courseOf(items, (item) => item.discharge_capacity_wh);

/** A value of each month or year, and where it begins and ends. `null` if too little is known. */
function courseOf(items: readonly EnergyItem[], read: (item: EnergyItem) => number | null) {
  const values = items.map(read);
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

/** Something of the battery that changes slowly. */
export interface Changing {
  readonly name: string;
  readonly unit: string;
  /** How much of what is stored makes one unit. */
  readonly factor: number;
  readonly courseOf: (items: readonly EnergyItem[]) => ReturnType<typeof courseOf>;
  /** From 0, so that a small loss does not look dramatic. */
  readonly scaleOf: (values: readonly (number | null)[]) => Scale;
  readonly textOf: (value: number | null) => string;
}

/** The same in the history and in the report of a year. */
export const COURSES: readonly Changing[] = [
  {
    ...{ name: '放電可能容量', unit: 'kWh', factor: 1000 },
    courseOf: capacityCourseOf,
    scaleOf: (values) => energyScale([values]),
    textOf: (value) => withUnit(formatEnergy(value), 'kWh'),
  },
  {
    ...{ name: '電池の健康度', unit: '%', factor: 1 },
    courseOf: healthCourseOf,
    scaleOf: () => PERCENT_SCALE,
    textOf: (value) => withUnit(formatPercent(value), '%'),
  },
];
