import {
  addDays,
  addMonths,
  formatDay,
  formatFullDay,
  formatMonth,
  partsOf,
  withUnit,
} from '../format';

/** The kinds of period, in the order in which they are offered. Each has its rules in {@link KINDS}. */
export type Kind = 'day' | 'week' | 'month' | 'year' | 'all';

/** What a row of the table is about, and a bar if there are any. */
export type Unit = 'hour' | 'day' | 'month' | 'year';

/** The ways to other periods of the same kind. */
interface Moves {
  /** The one that contains the present day. */
  readonly present: string;
  /** The one before and the one after, for the buttons that lead there. */
  readonly previous: string;
  readonly next: string;
  /** For the button that leads to any of them. */
  readonly choose: string;
  /** The day that is chosen after moving by so many periods. */
  readonly by: (date: string, count: number) => string;
}

interface Rules {
  readonly name: string;
  /** How one speaks of this one. */
  readonly self: string;
  /** `null` if there are no others. */
  readonly moves: Moves | null;
  /** Its first day, of the one that contains this day. */
  readonly from: (date: string) => string;
  /** The day after its last one. */
  readonly to: (from: string) => string;
  /** `first` is the first day with data, `null` as long as that is not known. */
  readonly title: (from: string, to: string, first: string | null) => string;
  readonly unit: Unit;
  /**
   * Whether the course of the power can be shown as well as the energy, which has a bar for each unit. The power
   * is only fetched for these: the server gives it for 31 days at most.
   */
  readonly hasPower: boolean;
  /**
   * Whether it is marked when something was different from usual. Of all of the time, this would only say that
   * there was something in a year.
   */
  readonly hasEvents: boolean;
}

const WEEK = 7;
const YEAR = 12;

/** No such device is older, and what comes later is out of the range of the server. */
const [FIRST_YEAR, LAST_YEAR] = [2000, 9000];

export const KINDS: Record<Kind, Rules> = {
  day: {
    name: '日',
    self: 'この日',
    moves: {
      present: '今日',
      previous: '前の日',
      next: '次の日',
      choose: '日付を選ぶ',
      by: addDays,
    },
    from: (date) => date,
    to: (from) => addDays(from, 1),
    title: formatFullDay,
    unit: 'hour',
    hasPower: true,
    hasEvents: true,
  },
  week: {
    name: '週',
    self: 'この週',
    moves: {
      present: '今週',
      previous: '前の週',
      next: '次の週',
      choose: '日付を選ぶ',
      by: (date, count) => addDays(date, count * WEEK),
    },
    // From Monday on.
    from: (date) => addDays(date, -((partsOf(date).weekday + 6) % WEEK)),
    to: (from) => addDays(from, WEEK),
    title: (from, to) => {
      const last = addDays(to, -1);
      const isSameYear = partsOf(from).year === partsOf(last).year;
      return `${formatFullDay(from)}～${isSameYear ? formatDay(last) : formatFullDay(last)}`;
    },
    unit: 'day',
    hasPower: true,
    hasEvents: true,
  },
  month: {
    name: '月',
    self: 'この月',
    moves: {
      present: '今月',
      previous: '前の月',
      next: '次の月',
      choose: '月を選ぶ',
      by: addMonths,
    },
    from: (date) => `${date.slice(0, 7)}-01`,
    to: (from) => addMonths(from, 1),
    title: formatMonth,
    unit: 'day',
    hasPower: false,
    hasEvents: true,
  },
  year: {
    name: '年',
    self: 'この年',
    moves: {
      present: '今年',
      previous: '前の年',
      next: '次の年',
      choose: '年を選ぶ',
      by: (date, count) => addMonths(date, count * YEAR),
    },
    from: (date) => `${date.slice(0, 4)}-01-01`,
    to: (from) => addMonths(from, YEAR),
    title: (from) => withUnit(partsOf(from).year, '年'),
    unit: 'month',
    hasPower: false,
    hasEvents: true,
  },
  all: {
    name: '全期間',
    self: '全期間',
    moves: null,
    // As much as the server answers at once. It leaves out what has not begun, and the years before the
    // first one with data are not shown, so this neither has to wait for that nor for the present day.
    from: () => `${FIRST_YEAR}-01-01`,
    to: (from) => addMonths(from, 100 * YEAR),
    title: (_from, _to, first) => (first === null ? '全期間' : `${formatFullDay(first)}～今日`),
    unit: 'year',
    hasPower: false,
    hasEvents: false,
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

/** Some whole days: from the first one up to the day after the last one. */
export type Days = Pick<Period, 'from' | 'to'>;

/** Whether the first record of the home is within some days. Not as long as nobody knows when that was. */
export const beginsIn = ({ from, to }: Days, firstDay: string | null): boolean =>
  firstDay !== null && from <= firstDay && firstDay < to;

export function periodOf(kind: Kind, date: string): Period {
  const from = KINDS[kind].from(date);
  return { kind, date, from, to: KINDS[kind].to(from) };
}

export function isSame(one: Period, other: Period): boolean {
  return one.kind === other.kind && one.from === other.from;
}

export function titleOf({ kind, from, to }: Period, first: string | null = null): string {
  return KINDS[kind].title(from, to, first);
}

/** The first day of a row or bar of the period. Not for hours. */
export function dateOf({ kind, from }: Period, index: number): string {
  const { unit } = KINDS[kind];
  return unit === 'day'
    ? addDays(from, index)
    : addMonths(from, unit === 'year' ? index * YEAR : index);
}

/** What is behind a row or a bar. An hour has nothing of its own. */
export const BEHIND = { hour: null, day: 'day', month: 'month', year: 'year' } as const;

/**
 * The longest title that a kind of period can have, so that there is room for all of them. The months and
 * days have two digits, and of the weeks, only those between two years have both.
 */
export function longestTitleOf(kind: Kind): string {
  return titleOf(periodOf(kind, '2026-12-28'), '2026-12-28');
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
  const { moves } = KINDS[kind];
  if (!moves || (count === 1 ? to > today : first !== null && from <= first)) return null;
  return within(moves.by(date, count), limits);
}

/** The day, or the nearest one that can be chosen. */
export function within(date: string, { first, today }: Limits): string {
  if (date > today) return today;
  return first !== null && date < first ? first : date;
}

/**
 * The day that is chosen on the way to a month or a year that begins on `from`: as after moving there, the
 * same one of the month or of the year.
 */
export function chosenIn(kind: 'month' | 'year', from: string, date: string, limits: Limits) {
  const [there, here] = [partsOf(from), partsOf(date)];
  const years = (there.year - here.year) * YEAR;
  return within(
    addMonths(date, kind === 'year' ? years : years + there.month - here.month),
    limits,
  );
}

/** What an address asks for. `date` is `null` for the present day, whichever that is. */
export interface Choice {
  readonly kind: Kind;
  readonly date: string | null;
}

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
