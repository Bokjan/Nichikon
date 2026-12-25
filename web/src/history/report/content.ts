import type { EnergyItem, Site, Summary } from '../../api/client';
import type { Side } from '../compare';
import { type Limits, type Period, periodOf } from '../period';
import { type Row, rowsOf } from '../rows';
import { wholeOf } from './statements';
import type { OtherData, ReportData } from './useReport';

/** What all parts of a report are made of. */
export interface Content {
  readonly data: ReportData;
  readonly site: Site;
  readonly limits: Limits;
  readonly period: Period;
  readonly summary: Summary;
  /** The days of a month, or the months of a year. */
  readonly rows: readonly Row[];
  /** The days of either. */
  readonly days: readonly Row[];
  /** All of it as one, and what is missing at its limits. */
  readonly whole: Side;
}

/** `null` as long as not all of that is there, or if there is nothing. */
export function contentOf(data: ReportData, site: Site, limits: Limits): Content | null {
  const { period } = data;
  const { timezone } = site;
  const { first } = limits;
  const { value: summary } = data.summary;
  const { value: items, time } = data.items;
  const { value: dayItems, time: dayTime } = data.days;
  if (!summary?.energy.has_data || !items || !dayItems || time === null || dayTime === null) {
    return null;
  }
  const whole = wholeOf(dayItems, period, first);
  if (!whole) return null;
  // The days of a year are rows of the same sort as those of a month.
  const rowsBy = (kind: Period['kind'], some: readonly EnergyItem[], asked: number) =>
    rowsOf({ ...period, kind }, some, asked, first, timezone);
  const rows = rowsBy(period.kind, items, time);
  const days = period.kind === 'month' ? rows : rowsBy('month', dayItems, dayTime);
  return { data, site, limits, period, summary, rows, days, whole };
}

/** The energy of another time, `null` if it is not there. */
export const sideOfOther = (other: OtherData | null, { first }: Limits): Side | null =>
  other?.days.value ? wholeOf(other.days.value, other.period, first) : null;

/** What a row of a period leads to in the history. */
export const choiceOf = (date: string, unit: 'day' | 'month') =>
  unit === 'day'
    ? ({ kind: 'day', date } as const)
    : ({ kind: 'month', date: periodOf('month', date).from } as const);
