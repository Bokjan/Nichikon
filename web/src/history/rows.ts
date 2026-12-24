import type { EnergyItem } from '../api/client';
import { limitsOf } from '../energy/power';
import { formatDay, formatMonth, partsOf, tight } from '../format';
import { hasEnergy, type Mark, marksOf } from './notes';
import {
  BEHIND,
  type Choice,
  chosenIn,
  dateOf,
  KINDS,
  type Limits,
  type Period,
  type Unit,
} from './period';

/** An hour, day, month or year of a period: a row of the table, and a bar of the charts. */
export interface Row {
  readonly item: EnergyItem;
  /** Its first day, which an hour does not have. */
  readonly date: string | null;
  readonly marks: readonly Mark[];
  /** Whether there was more to come when it was fetched. */
  readonly isOpen: boolean;
  /** Whether it was over before the first reading of the home. Nothing is missing then. */
  readonly isBefore: boolean;
}

/** Which item is shown first: of all of the time, the first one with data, and otherwise that of the start. */
export function firstShown(period: Period, items: readonly EnergyItem[]): number {
  if (period.kind !== 'all') return 0;
  const first = items.findIndex((item) => item.has_data);
  return first === -1 ? items.length : first;
}

/** Everything of a period that has begun, except for what is before {@link firstShown}. */
export function rowsOf(
  period: Period,
  items: readonly EnergyItem[],
  asked: number,
  firstDay: string | null,
): Row[] {
  const { unit } = KINDS[period.kind];
  const isNew = firstDay !== null && period.from <= firstDay;
  const marks = marksOf(items, asked, isNew);
  const first = items.findIndex((item) => item.has_data);
  const hasNothingBefore = items[first]?.gap_from === null && !items[first]?.device_replaced;
  // As long as the first day is not known, what has no gap before it tells the same.
  const isFirst = isNew || (firstDay === null && hasNothingBefore);
  const rows = items.map((item, index) => ({
    item,
    date: unit === 'hour' ? null : dateOf(period, index),
    marks: marks[index] ?? [],
    isOpen: asked < limitsOf(item).end,
    isBefore: isFirst && index < first,
  }));
  return rows.slice(firstShown(period, items));
}

type Dated = Exclude<Unit, 'hour'>;

/** How the days, months and years are called where the period is clear, and where it is not. */
export const NAMES: Record<
  Dated,
  { short: (date: string) => string; full: (date: string) => string }
> = {
  day: { short: (date) => tight(partsOf(date).day, '日'), full: formatDay },
  month: { short: (date) => tight(partsOf(date).month, '月'), full: formatMonth },
  year: {
    short: (date) => tight(partsOf(date).year, '年'),
    full: (date) => tight(partsOf(date).year, '年'),
  },
};

/** 「3日、5日～8日」 of the rows for which something is true, up to `most` of them. Empty if there are none. */
export function namesOf(
  rows: readonly Row[],
  unit: Dated,
  isMeant: (row: Row) => boolean,
  most = Number.POSITIVE_INFINITY,
): string {
  const runs: { from: string; to: string }[] = [];
  let isRunning = false;
  for (const row of rows) {
    if (row.date === null || !isMeant(row)) {
      isRunning = false;
      continue;
    }
    const name = NAMES[unit].short(row.date);
    const last = runs.at(-1);
    if (isRunning && last) last.to = name;
    else runs.push({ from: name, to: name });
    isRunning = true;
  }
  const names = runs.map(({ from, to }) => (from === to ? from : `${from}～${to}`));
  return `${names.slice(0, most).join('、')}${names.length > most ? 'など' : ''}`;
}

/** Whether there is no energy, although there could be some. */
export const isMissing = ({ item, isBefore }: Row) => !isBefore && !hasEnergy(item);

/** Where a row or a bar leads to. `null` if that has not begun, or was before the first record. */
export function addressBehind(
  period: Period,
  date: string,
  addressOf: (choice: Choice) => string,
  limits: Limits,
): string | null {
  const kind = BEHIND[KINDS[period.kind].unit];
  const { first, today } = limits;
  if (kind === null || date > today) return null;
  if (first !== null && KINDS[kind].to(date) <= first) return null;
  // On the way to a month, the day that was chosen stays the same as when moving between months.
  const chosen = kind === 'day' ? date : chosenIn(kind, date, period.date, limits);
  return addressOf({ kind, date: chosen });
}
