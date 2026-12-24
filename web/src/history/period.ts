import { addDays, formatDay, formatFullDay, partsOf } from '../format';

/**
 * The kinds of period, in the order in which they are offered. Each has its rules in {@link KINDS}.
 * Months, years and all of the time will come here as well.
 */
export type Kind = 'day' | 'week';

interface Rules {
  readonly name: string;
  /** The one that contains the present day. */
  readonly present: string;
  /** The one before and the one after, for the buttons that lead there. */
  readonly previous: string;
  readonly next: string;
  /** How one speaks of this one. */
  readonly self: string;
  /** Its first day, of the one that contains this day. */
  readonly from: (date: string) => string;
  /** The day after its last one. */
  readonly to: (from: string) => string;
  /** The day that is chosen after moving by so many periods. */
  readonly move: (date: string, count: number) => string;
  readonly title: (from: string, to: string) => string;
  /** What a row of the table is about. */
  readonly unit: 'hour' | 'day';
}

const WEEK = 7;

export const KINDS: Record<Kind, Rules> = {
  day: {
    name: '日',
    present: '今日',
    previous: '前の日',
    next: '次の日',
    self: 'この日',
    from: (date) => date,
    to: (from) => addDays(from, 1),
    move: addDays,
    title: formatFullDay,
    unit: 'hour',
  },
  week: {
    name: '週',
    present: '今週',
    previous: '前の週',
    next: '次の週',
    self: 'この週',
    // From Monday on.
    from: (date) => addDays(date, -((partsOf(date).weekday + 6) % WEEK)),
    to: (from) => addDays(from, WEEK),
    move: (date, count) => addDays(date, count * WEEK),
    title: (from, to) => {
      const last = addDays(to, -1);
      const isSameYear = partsOf(from).year === partsOf(last).year;
      return `${formatFullDay(from)}～${isSameYear ? formatDay(last) : formatFullDay(last)}`;
    },
    unit: 'day',
  },
};

export interface Period {
  readonly kind: Kind;
  /**
   * The day that was chosen. Another kind of period shows the one that contains it, so it stays the
   * same on the way from a day to its week and back.
   */
  readonly date: string;
  readonly from: string;
  /** The day after the last one. */
  readonly to: string;
}

export function periodOf(kind: Kind, date: string): Period {
  const from = KINDS[kind].from(date);
  return { kind, date, from, to: KINDS[kind].to(from) };
}

export function isSame(one: Period, other: Period): boolean {
  return one.kind === other.kind && one.from === other.from;
}

export function titleOf({ kind, from, to }: Period): string {
  return KINDS[kind].title(from, to);
}

/**
 * The longest title that a kind of period can have, so that there is room for all of them. The months and
 * days have two digits, and of the weeks, only those between two years have both.
 */
export function longestTitleOf(kind: Kind): string {
  return titleOf(periodOf(kind, '2026-12-28'));
}

/** The days that can be chosen. `first` is `null` if it is not known, or if there is no data. */
export interface Limits {
  readonly first: string | null;
  readonly today: string;
}

/**
 * The day that is chosen after moving by one period, `null` if there is nothing. It stays within the
 * limits, so that the first week can be reached from any day of the second one.
 */
export function moved({ kind, date, from, to }: Period, count: 1 | -1, limits: Limits) {
  const { first, today } = limits;
  if (count === 1 ? to > today : first !== null && from <= first) return null;
  const target = KINDS[kind].move(date, count);
  if (target > today) return today;
  return first !== null && target < first ? first : target;
}

/** What an address asks for. `date` is `null` for the present day, whichever that is. */
export interface Choice {
  readonly kind: Kind;
  readonly date: string | null;
}

/** No such device is older, and what comes later is out of the range of the server. */
const [FIRST_YEAR, LAST_YEAR] = [2000, 9000];

/** Reads the end of an address, such as `week` and `2026-12-24`. `null` if it means nothing. */
export function readChoice(kind: string | undefined, date: string | undefined): Choice | null {
  if (kind === undefined) return { kind: 'day', date: null };
  if (!Object.hasOwn(KINDS, kind)) return null;
  if (date !== undefined && !isDate(date)) return null;
  return { kind: kind as Kind, date: date ?? null };
}

export function isDate(text: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(text)) return false;
  const time = new Date(`${text}T00:00:00Z`);
  // Some browsers make the 30th of February a day in March.
  if (Number.isNaN(time.getTime()) || time.toISOString().slice(0, 10) !== text) return false;
  const { year } = partsOf(text);
  return FIRST_YEAR <= year && year <= LAST_YEAR;
}

/**
 * The address of a period. Without a date, it is the present one, and stays that after midnight or
 * when it is opened again another day.
 */
export function addressOf(siteId: number, { kind, date }: Choice): string {
  const base = `/sites/${siteId}/history`;
  if (date === null) return kind === 'day' ? base : `${base}/${kind}`;
  return `${base}/${kind}/${date}`;
}
