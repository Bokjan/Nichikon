import type { EnergyItem, Summary } from '../api/client';
import { AMOUNTS } from '../energy/columns';
import { DOUBTS, doubtsOf } from '../energy/doubts';
import { limitsOf, TOLERANCE_MS } from '../energy/power';
import { selfConsumption, selfSufficiency } from '../energy/shares';
import {
  addDays,
  addMonths,
  formatEnergy,
  formatMinute,
  formatPercent,
  knowsZone,
  NONE,
  partsOf,
} from '../format';
import { hasEnergy } from './notes';
import { type Days, KINDS, type Kind, type Period, periodOf } from './period';

/** With what a period is compared: with the one before, or with the same one of the year before. */
export type Compare = 'previous' | 'year';

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;

/** What can be chosen for each kind of period, and how one speaks of it. */
export const COMPARES: Record<Kind, readonly { value: Compare; name: string; short: string }[]> = {
  day: [
    { value: 'previous', name: '前日', short: '前日' },
    { value: 'year', name: '前年の同じ日', short: '前年' },
  ],
  week: [
    { value: 'previous', name: '前週', short: '前週' },
    { value: 'year', name: '前年の同じ週', short: '前年' },
  ],
  month: [
    { value: 'previous', name: '前月', short: '前月' },
    { value: 'year', name: '前年の同じ月', short: '前年' },
  ],
  // Both are the same here. From a month of it, one comes to the same month of the year before.
  year: [{ value: 'year', name: '前年', short: '前年' }],
  all: [],
};

const PARAMETER = 'compare';

/** Reads the end of an address. What means nothing there is no comparison. */
export function readCompare(search: string): Compare | null {
  const value = new URLSearchParams(search).get(PARAMETER);
  return value === 'previous' || value === 'year' ? value : null;
}

export function compareSearch(compare: Compare | null): string {
  return compare === null ? '' : `?${PARAMETER}=${compare}`;
}

/** The choice as this kind of period offers it, `null` if that is none. */
export function offered(kind: Kind, compare: Compare | null) {
  if (compare === null) return null;
  const choices = COMPARES[kind];
  return choices.find(({ value }) => value === compare) ?? choices[0] ?? null;
}

/** So many weeks before, a week has nearly the same dates, and the same days of the week. */
const WEEKS_IN_YEAR = 52;

/** The other period, `null` if there is none: a 29th of February has none in the year before. */
export function otherOf({ kind, from }: Period, compare: Compare): Period | null {
  const other = (date: string) => periodOf(kind, date);
  switch (kind) {
    case 'day': {
      if (compare === 'previous') return other(addDays(from, -1));
      const date = addMonths(from, -12);
      return partsOf(date).day === partsOf(from).day ? other(date) : null;
    }
    case 'week':
      return other(addDays(from, compare === 'previous' ? -7 : -7 * WEEKS_IN_YEAR));
    case 'month':
      return other(addMonths(from, compare === 'previous' ? -1 : -12));
    case 'year':
      return other(addMonths(from, -12));
    case 'all':
      return null;
  }
}

/** The parts of two periods whose totals are compared. */
export interface Common {
  readonly here: Days;
  readonly there: Days;
  /** Whether that is all of both. */
  readonly isWhole: boolean;
}

/**
 * The part of a period that is over, in whole days, and the same part of the other one: up to the same day
 * of the week, of the month or of the year. `null` if there is no such day yet. Of a day, there are hours: see
 * `sameHours`.
 */
export function commonDays(period: Period, other: Period, today: string): Common | null {
  const { kind, from, to } = period;
  if (today >= to) return { here: period, there: other, isWhole: true };
  if (today <= from) return null;
  const yesterday = addDays(today, -1);
  const last =
    kind === 'year'
      ? addMonths(yesterday, -12)
      : addDays(other.from, (Date.parse(yesterday) - Date.parse(from)) / DAY_MS);
  const end = addDays(last, 1);
  // The month before can be shorter.
  const isBeyond = end > other.to;
  return {
    here: { from, to: today },
    there: { from: other.from, to: isBeyond ? other.to : end },
    isWhole: false,
  };
}

/** The energy of some time, and what decides whether it can be compared. In milliseconds. */
export interface Side {
  readonly energy: EnergyItem;
  /** For how long at the start the home had no readings yet. */
  readonly late: number;
  /** For how long readings are missing, wherever that is. */
  readonly missing: number;
}

const MINUTE_MS = 60_000;

export function sideOf({ energy, expected_samples }: Summary): Side {
  const { start, end } = limitsOf(energy);
  const expected = expected_samples * MINUTE_MS;
  return {
    energy,
    late: energy.gap_from === null ? Math.max(end - start - expected, 0) : 0,
    missing: Math.max(expected - energy.samples * MINUTE_MS, 0),
  };
}

/** Some hours after each other as one. `null` without any. */
export function sideOfHours(hours: readonly EnergyItem[]): Side | null {
  const [first, last] = [hours[0], hours.at(-1)];
  if (!first || !last) return null;
  const known = hours.filter(hasEnergy);
  const sum = (of: (item: EnergyItem) => number | null) => {
    const values = hours.map(of).filter((value) => value !== null);
    return values.length === 0 ? null : values.reduce((a, b) => a + b, 0);
  };
  const count = (of: (item: EnergyItem) => number) => sum(of) ?? 0;
  const { start } = limitsOf(first);
  const { end } = limitsOf(last);
  const [begun] = known;
  const isNew = begun !== undefined && begun.gap_from === null && !begun.device_replaced;
  const samples = count((item) => item.samples);
  const gap = begun?.gap_from ?? null;
  return {
    energy: {
      ...last,
      ...{ start: first.start, samples },
      pv_wh: sum((item) => item.pv_wh),
      house_wh: sum((item) => item.house_wh),
      bought_wh: sum((item) => item.bought_wh),
      sold_wh: sum((item) => item.sold_wh),
      charged_wh: sum((item) => item.charged_wh),
      discharged_wh: sum((item) => item.discharged_wh),
      // A gap within these hours changes nothing.
      gap_from: gap !== null && Date.parse(gap) < start ? gap : null,
      energy_until: known.at(-1)?.energy_until ?? null,
      device_replaced: hours.some((item) => item.device_replaced),
      resets: count((item) => item.resets),
      implausible: count((item) => item.implausible),
      has_data: hours.some((item) => item.has_data),
    },
    late: isNew ? Math.max(limitsOf(begun).end - start - begun.samples * MINUTE_MS, 0) : 0,
    missing: Math.max(end - start - samples * MINUTE_MS, 0),
  };
}

/** The server has the last reading of an hour a little later. */
const COUNTED_AFTER_MS = 2 * MINUTE_MS;

/**
 * The hours of a day that were over when they were fetched, and those of the other day up to the same time.
 * `until` is that time, such as 13時, by the hour that ends then. `null` if there is none yet.
 */
export function sameHours(
  here: readonly EnergyItem[],
  there: readonly EnergyItem[],
  asked: number,
  timeZone: string,
): { here: EnergyItem[]; there: EnergyItem[]; until: string } | null {
  const over = here.filter((item) => limitsOf(item).end + COUNTED_AFTER_MS <= asked);
  const last = over.at(-1);
  if (!last) return null;
  // The last hour ends at 24, and not at 0 of the next day.
  const until = `${Number.parseInt(formatMinute(last.start, timeZone), 10) + 1}時`;
  if (!knowsZone(timeZone)) return { here: over, there: there.slice(0, over.length), until };
  // By the clock. Where it changes, one of the days has an hour more, and what is said tells how long they are.
  const latest = formatMinute(last.start, timeZone).padStart(5, '0');
  return {
    here: over,
    there: there.filter(({ start }) => formatMinute(start, timeZone).padStart(5, '0') <= latest),
    until,
  };
}

/** What is less than this share of the time makes no difference that anybody could see. */
const SMALL_PART = 0.01;
/** Of less than this, a percentage would make a lot of what is nearly nothing. */
const LEAST_WH = 1000;
const MOST_PERCENT = 200;

export interface Difference {
  readonly place: 'solar' | 'house' | 'grid' | 'battery' | null;
  readonly name: string;
  readonly unit: string;
  readonly here: string;
  readonly there: string;
  /** With its sign. {@link NONE} if there is none, or if it would mislead. */
  readonly difference: string;
  /** 「15 %」 with its sign, where that means something. */
  readonly percent: string | null;
  /** The difference in words. */
  readonly words: string;
}

export interface Comparison {
  readonly rows: readonly Difference[];
  /** What has to be known about it, and why there is no difference if there is none. */
  readonly notes: readonly string[];
}

/** 「+1.6」, 「−1.6」 or 「±0.0」. */
function signed(value: number, digits: number): string {
  const text = Math.abs(value).toFixed(digits);
  if (Number(text) === 0) return `±${text}`;
  return `${value > 0 ? '+' : '−'}${text}`;
}

/** Compares two times. `names` is how one speaks of them. */
export function compareSides(
  here: Side,
  there: Side,
  names: { here: string; there: string },
): Comparison {
  const notes = [...obstacles(here, names.here), ...obstacles(there, names.there)];
  const isComparable = notes.length === 0;
  const [length, other] = [lengthOf(here), lengthOf(there)];
  const isSameLength = Math.abs(length - other) <= SMALL_PART * Math.max(length, other);
  if (!isComparable) notes.push('このため、差は示しません。');
  else if (!isSameLength) {
    notes.push(
      `長さが違います（${lengthText(length, other)}と${lengthText(other, length)}）。差にはその分も含みます。`,
    );
  }
  // Those of the period on the screen are beside its totals.
  notes.push(...doubtsOf(there.energy).map((doubt) => `${names.there}：${DOUBTS[doubt]}`));

  const amounts = AMOUNTS.map(({ place, name, of }): Difference => {
    const [a, b] = [of(here.energy), of(there.energy)];
    const [text, otherText] = [formatEnergy(a), formatEnergy(b)];
    const row = { place, name, unit: 'kWh', here: text, there: otherText };
    if (!isComparable || a === null || b === null) return { ...row, ...UNKNOWN };
    // Of what is shown, so that it can be checked.
    const difference = Number(text) - Number(otherText);
    const percent = Math.round(((a - b) / b) * 100);
    const isTelling =
      isSameLength && b >= LEAST_WH && Math.abs(percent) <= MOST_PERCENT && percent !== 0;
    return {
      ...row,
      difference: signed(difference, 1),
      percent: isTelling ? `${signed(percent, 0)} %` : null,
      words: words(difference, `${Math.abs(difference).toFixed(1)} kWh`),
    };
  });
  const shares = [
    { name: '自給率', of: selfSufficiency },
    { name: '自家消費率', of: selfConsumption },
  ].map(({ name, of }): Difference => {
    const [a, b] = [of(here.energy), of(there.energy)];
    const row = { place: null, name, unit: '%', here: formatPercent(a), there: formatPercent(b) };
    if (!isComparable || a === null || b === null) return { ...row, ...UNKNOWN };
    const difference = Math.round(a) - Math.round(b);
    return {
      ...row,
      difference: `${signed(difference, 0)} pt`,
      percent: null,
      words: words(difference, `${Math.abs(difference)} ポイント`, '高い', '低い'),
    };
  });
  return { rows: [...amounts, ...shares], notes };
}

const UNKNOWN = { difference: NONE, percent: null, words: '差は示せません' };

function words(difference: number, amount: string, more = '多い', less = '少ない'): string {
  if (Number(difference.toFixed(1)) === 0) return '同じ';
  return `${amount}${difference > 0 ? more : less}`;
}

function lengthOf({ energy }: Side): number {
  const { start, end } = limitsOf(energy);
  return end - start;
}

/** 「31日」, or in hours if a day is not enough to tell the two apart. */
function lengthText(length: number, other: number): string {
  const isInDays = Math.abs(length - other) >= DAY_MS / 2;
  return isInDays ? `${Math.round(length / DAY_MS)}日` : `${Math.round(length / HOUR_MS)}時間`;
}

/** Why the energy of some time is not that of all of it, or more than that. */
function obstacles(side: Side, name: string): string[] {
  const { energy, late, missing } = side;
  if (!hasEnergy(energy)) return [`${name}の測定値はありません。`];
  const { start, end } = limitsOf(energy);
  const isMuch = (time: number) => time > Math.max(SMALL_PART * (end - start), TOLERANCE_MS);
  const reasons: string[] = [];
  if (energy.gap_from !== null && isMuch(start - Date.parse(energy.gap_from))) {
    reasons.push(`${name}の値には、前から測定が途切れていた間の分も入っています。`);
  }
  if (isMuch(late)) reasons.push(`${name}は、途中から測定を始めました。`);
  if (energy.energy_until !== null && isMuch(end - Date.parse(energy.energy_until))) {
    reasons.push(`${name}は、終わりの測定が途切れています。`);
  }
  if (energy.device_replaced && isMuch(missing)) {
    reasons.push(`${name}は、機器の交換で測定が途切れた間の分を含みません。`);
  }
  return reasons;
}

/** Above the two columns: how the period and the other one differ, as short as possible. */
export function columnNames(period: Period, other: Period, compare: Compare): [string, string] {
  const [here, there] = [partsOf(period.from), partsOf(other.from)];
  if (compare === 'year' || period.kind === 'year') return [`${here.year}年`, `${there.year}年`];
  switch (period.kind) {
    case 'day':
      return [`${here.day}日`, `${there.day}日`];
    case 'month':
      return [`${here.month}月`, `${there.month}月`];
    default:
      return [KINDS[period.kind].self, '前週'];
  }
}

const WEEKDAYS = '日月火水木金土';

/** 「1日～23日」: which part of the two is compared, if they are not over. */
export function partText(kind: Kind, { here }: Common): string {
  const last = addDays(here.to, -1);
  const [from, to] = [partsOf(here.from), partsOf(last)];
  if (kind === 'week') {
    const [first, final] = [WEEKDAYS[from.weekday], WEEKDAYS[to.weekday]];
    return first === final ? `${first}曜日` : `${first}曜日～${final}曜日`;
  }
  if (kind === 'month') return from.day === to.day ? '1日' : `1日～${to.day}日`;
  const day = `${to.month}月${to.day}日`;
  return to.month === 1 && to.day === 1 ? day : `1月1日～${day}`;
}

/** How one speaks of the other period: 「前月」, 「前年」. */
export function nameOf(kind: Kind, compare: Compare): string {
  return offered(kind, compare)?.short ?? '';
}

/** 「2025年」 before a date of the other period if that is another year than beside it, and otherwise nothing. */
export function yearText(date: string, beside: string): string {
  const { year } = partsOf(date);
  return year === partsOf(beside).year ? '' : `${year}年`;
}

/** The same with its dates, as short as they are clear: 「前月（11月）」, 「前年（2025年12月22日～）」. */
export function paleName(other: Period, period: Period, compare: Compare): string {
  const { year, month, day } = partsOf(other.from);
  const inYear = yearText(other.from, period.from);
  const date = {
    day: `${inYear}${month}月${day}日`,
    week: `${inYear}${month}月${day}日～`,
    month: `${inYear}${month}月`,
    year: `${year}年`,
    all: '',
  }[period.kind];
  return `${nameOf(period.kind, compare)}（${date}）`;
}
