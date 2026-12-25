import { addDays } from '../../format';
import { isDate, KINDS, type Limits, type Period, periodOf } from '../period';
import { FINAL_AFTER_DAYS } from '../usePeriod';

/** Reads the end of an address: `2026-11` for a month, or `2026` for a year. `null` if it means nothing. */
export function readReport(text: string | undefined): Period | null {
  const [, year, month] = /^(\d{4})(-\d{2})?$/.exec(text ?? '') ?? [];
  if (year === undefined) return null;
  const date = `${year}${month ?? '-01'}-01`;
  return isDate(date) ? periodOf(month === undefined ? 'year' : 'month', date) : null;
}

/** The address of the report of a month or a year. */
export const reportAddress = (siteId: number, { kind, from }: Pick<Period, 'kind' | 'from'>) =>
  `/sites/${siteId}/history/report/${from.slice(0, kind === 'year' ? 4 : 7)}`;

/** Whether there can be a report: of a month or a year that is over, and not before the first record. */
export function hasReport({ kind, to }: Period, { first, today }: Limits): boolean {
  if (kind !== 'month' && kind !== 'year') return false;
  return to <= today && (first === null || first < to);
}

/** The one before or after it. `null` if there is no report of that. */
export function beside({ kind, from }: Period, count: 1 | -1, limits: Limits): Period | null {
  const date = KINDS[kind].moves?.by(from, count);
  const other = date === undefined ? null : periodOf(kind, date);
  return other && hasReport(other, limits) ? other : null;
}

/** The last day on which readings can still arrive that change it. `null` once that is over. */
export function changesUntil({ to }: Period, today: string): string | null {
  const last = addDays(to, FINAL_AFTER_DAYS - 1);
  return today <= last ? last : null;
}

/** On so many days, 「現在」 says that there are new ones. */
const NEW_FOR_DAYS = 7;

/** The month that has just ended, and in January the year as well. None after the first week of a month. */
export function newReports(today: string): Period[] {
  const month = periodOf('month', KINDS.month.from(today));
  if (today >= addDays(month.from, NEW_FOR_DAYS)) return [];
  const last = addDays(month.from, -1);
  const year = periodOf('year', last);
  return [periodOf('month', last), ...(year.to === month.from ? [year] : [])];
}
