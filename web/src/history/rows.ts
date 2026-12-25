import type { EnergyItem } from '../api/client';
import type { Doubt } from '../energy/doubts';
import { limitsOf } from '../energy/power';
import { formatDay, formatMonth, partsOf, withUnit } from '../format';
import { type Hour, hoursOfItems } from './hours';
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
  /** Its first day. An hour has none, but is one by the clock. */
  readonly date: string | null;
  readonly hour: Hour | null;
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

/** Whether the first record of the home is among these items: the first one of them with data knows of nothing before. */
export function hasBeginning(items: readonly EnergyItem[]): boolean {
  const first = items.find((item) => item.has_data);
  return first !== undefined && first.gap_from === null && !first.device_replaced;
}

/** Everything of a period that has begun, except for what is before {@link firstShown}. */
export function rowsOf(
  period: Period,
  items: readonly EnergyItem[],
  asked: number,
  firstDay: string | null,
  timeZone: string,
): Row[] {
  const { unit } = KINDS[period.kind];
  const isNew = firstDay !== null && period.from <= firstDay;
  const marks = marksOf(items, asked, isNew);
  const first = items.findIndex((item) => item.has_data);
  // As long as the first day is not known, what has no gap before it tells the same.
  const isFirst = isNew || (firstDay === null && hasBeginning(items));
  const hours = unit === 'hour' ? hoursOfItems(items, timeZone) : [];
  const rows = items.map((item, index) => ({
    item,
    hour: hours[index] ?? null,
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
  day: { short: (date) => withUnit(partsOf(date).day, '日'), full: formatDay },
  month: { short: (date) => withUnit(partsOf(date).month, '月'), full: formatMonth },
  year: {
    short: (date) => withUnit(partsOf(date).year, '年'),
    full: (date) => withUnit(partsOf(date).year, '年'),
  },
};

/** What a row or a bar is about. */
export type Named = Pick<Row, 'date' | 'hour'>;

/** From where to where it goes, in short. Only hours have an end of their own: 「13時」 to 「14時」. */
function limitNames({ date, hour }: Named, unit: Unit): { from: string; to: string } {
  if (unit === 'hour') return hour ?? { from: '', to: '' };
  const name = NAMES[unit].short(date ?? '');
  return { from: name, to: name };
}

const inOne = ({ from, to }: { from: string; to: string }) =>
  from === to ? from : `${from}～${to}`;

/** 「3日」, 「13時～14時」 */
export const shortNameOf = (row: Named, unit: Unit) => inOne(limitNames(row, unit));

/** 「12月3日（木）」, 「13時～14時」 */
export const fullNameOf = (row: Named, unit: Unit) =>
  unit === 'hour' ? shortNameOf(row, unit) : NAMES[unit].full(row.date ?? '');

/** Some rows after each other. */
export interface Run {
  /** 「5日～8日」 */
  readonly name: string;
  readonly first: Row;
}

/** The rows for which something is true. Those that follow each other are one. */
export function runsOf(
  rows: readonly Row[],
  unit: Unit,
  isMeant: (row: Row) => boolean,
): readonly Run[] {
  const runs: { from: string; to: string; first: Row }[] = [];
  let isRunning = false;
  for (const row of rows) {
    if (!isMeant(row)) {
      isRunning = false;
      continue;
    }
    const { from, to } = limitNames(row, unit);
    const last = runs.at(-1);
    if (isRunning && last) last.to = to;
    else runs.push({ from, to, first: row });
    isRunning = true;
  }
  return runs.map((run) => ({ name: inOne(run), first: run.first }));
}

/** 「3日、5日～8日」 of the rows for which something is true, up to `most` of them. Empty if there are none. */
export function namesOf(
  rows: readonly Row[],
  unit: Unit,
  isMeant: (row: Row) => boolean,
  most = Number.POSITIVE_INFINITY,
): string {
  const names = runsOf(rows, unit, isMeant).map(({ name }) => name);
  return `${names.slice(0, most).join('、')}${names.length > most ? 'など' : ''}`;
}

/** More days than that would make a note too long. */
const MOST_NAMES = 3;

/** Where something is that makes the totals wrong: 「3日、5日」. `null` if no row says so. */
export const whereIn = (rows: readonly Row[], unit: Unit) => (doubt: Doubt) =>
  namesOf(rows, unit, ({ marks }) => marks.includes(doubt), MOST_NAMES) || null;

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
