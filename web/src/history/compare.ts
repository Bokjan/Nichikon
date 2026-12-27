import type { EnergyItem } from '../api/client';
import type { Key } from '../charts/parts';
import { AMOUNTS, type Energy, hasEnergy } from '../energy/columns';
import { DOUBTS, type Doubt, type Doubtful, doubtsOf } from '../energy/doubts';
import { limitsOf, TOLERANCE_MS } from '../energy/power';
import { consumptionIn, type Part, piecesOf, sufficiencyIn } from '../energy/split';
import { SETTLED_AFTER_MS } from '../energy/update';
import {
  addDays,
  addMonths,
  formatEnergy,
  formatMinute,
  knowsZone,
  NONE,
  partsOf,
  withUnit,
} from '../format';
import {
  chosenIn,
  type Days,
  isDate,
  KINDS,
  type Kind,
  type Limits,
  type Period,
  periodOf,
  titleOf,
  within,
} from './period';

/** The period that contains a day. It stays the same while one moves to others. */
type Fixed = `${number}-${number}-${number}`;

/**
 * With what a period is compared: with the one before, with the same one of the year before, or with the one that
 * contains some day.
 */
export type Compare = 'previous' | 'year' | Fixed;

export const isFixed = (compare: Compare): compare is Fixed =>
  compare !== 'previous' && compare !== 'year';

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;

/** What moves along with each kind of period, and how one speaks of it. */
export const COMPARES: Record<
  Kind,
  readonly { value: 'previous' | 'year'; name: string; short: string }[]
> = {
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

/**
 * Reads the end of an address. What means nothing there is no comparison, and neither is a day after `today`. One
 * before the first record is, and the screen says when the records began.
 */
export function readCompare(search: string, today?: string): Compare | null {
  const value = new URLSearchParams(search).get(PARAMETER);
  if (value === 'previous' || value === 'year') return value;
  if (value === null || (today !== undefined && value > today)) return null;
  return compareOn(value);
}

/** The comparison with the period that contains a day, `null` if there is no such day. */
export const compareOn = (date: string) => (isDate(date) ? (date as Fixed) : null);

export function compareSearch(compare: Compare | null): string {
  return compare === null ? '' : `?${PARAMETER}=${compare}`;
}

/** What is chosen, as this kind of period has it. `null` if that is none. */
export function offered(kind: Kind, compare: Compare | null): Compare | null {
  const choices = COMPARES[kind];
  if (compare === null || choices.length === 0) return null;
  if (isFixed(compare)) return compare;
  return (choices.find(({ value }) => value === compare) ?? choices[0])?.value ?? null;
}

/** So many weeks before, a week has nearly the same dates, and the same days of the week. */
const WEEKS_IN_YEAR = 52;

/** The other period, `null` if there is none: a 29th of February has none in the year before. */
export function otherOf({ kind, from }: Period, compare: Compare): Period | null {
  const other = (date: string) => periodOf(kind, date);
  if (kind !== 'all' && isFixed(compare)) return other(compare);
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

/**
 * The day of another period with which the choice of one begins: the one that was chosen in it, and otherwise the same
 * one of the week, of the month or of the year.
 */
export function dayIn(other: Period, period: Period, compare: Compare | null, limits: Limits) {
  if (compare && isFixed(compare)) return within(compare, limits);
  const { kind, date, from } = period;
  if (kind === 'month' || kind === 'year') return chosenIn(kind, other.from, date, limits);
  return within(addDays(date, lengthInDays({ from, to: other.from })), limits);
}

/** Which part of two periods is compared. */
export type Common =
  /** If one of them is today, the hours of that that are over. Which ones that are is up to {@link sameHours}. */
  | { readonly by: 'hours' }
  | {
      readonly by: 'days';
      readonly here: Days;
      readonly there: Days;
      /** Whether that is all of both. */
      readonly isWhole: boolean;
    };

/**
 * What is over of both, in whole days: all, or up to the same day of the week, of the month or of the year. `null`
 * if there is no such day yet. Only one of two different periods can contain the present day, but that can be either.
 */
export function commonOf(period: Period, other: Period, today: string): Common | null {
  const isOver = ({ to }: Period) => to <= today;
  if (isOver(period) && isOver(other)) {
    return { by: 'days', here: period, there: other, isWhole: true };
  }
  const isHere = !isOver(period);
  const [open, over] = isHere ? [period, other] : [other, period];
  if (open.kind === 'day' && today === open.from) return { by: 'hours' };
  if (today <= open.from) return null;
  const yesterday = addDays(today, -1);
  const years = partsOf(over.from).year - partsOf(open.from).year;
  const last =
    open.kind === 'year'
      ? addMonths(yesterday, 12 * years)
      : addDays(over.from, lengthInDays({ from: open.from, to: yesterday }));
  const end = addDays(last, 1);
  const ofOpen = { from: open.from, to: today };
  // A month that is over can be shorter.
  const isBeyond = end > over.to;
  const ofOver = { from: over.from, to: isBeyond ? over.to : end };
  const [here, there] = isHere ? [ofOpen, ofOver] : [ofOver, ofOpen];
  return { by: 'days', here, there, isWhole: false };
}

/** How many days there are. */
export const lengthInDays = ({ from, to }: Days) => (Date.parse(to) - Date.parse(from)) / DAY_MS;

/**
 * What is known of some hours or days as one. Only what can be added up or follows from all of them: what an item has
 * besides, such as its faults, is not here, or that of a single one would look like that of all.
 */
export type Sum = Energy &
  Doubtful &
  Pick<EnergyItem, 'start' | 'end' | 'samples' | 'gap_from' | 'energy_until' | 'has_data'>;

/**
 * The energy of some time, and for how long something was so that it is not all of it, or more. In
 * milliseconds. Each of these is about what was missing at that place: what is missing elsewhere changes
 * nothing, since the energy is the difference of counters.
 */
export interface Side {
  readonly energy: Sum;
  /** Whose energy before the start it has as well. */
  readonly before: number;
  /** Before the first record of the home. */
  readonly late: number;
  /** At the end, whose energy counts for a later time. */
  readonly cut: number;
  /** Around the change of a device. Nobody knows the energy of that. */
  readonly lost: number;
  /** In which a counter started again, or could not be read right. Nobody knows how much was counted by then. */
  readonly untraced: number;
  /** The amounts of which a part is not known, although others are. */
  readonly partial: readonly string[];
}

const MINUTE_MS = 60_000;

/**
 * Some hours or days after each other as one. `null` without any. `isFirst` says that the first record of the
 * home is among them.
 */
export function sideOf(items: readonly EnergyItem[], isFirst: boolean): Side | null {
  const [first, last] = [items[0], items.at(-1)];
  if (!first || !last) return null;
  const { start } = limitsOf(first);
  const { end } = limitsOf(last);
  const known = items.filter(hasEnergy);
  const sum = (of: (item: EnergyItem) => number | null) => {
    const values = items.map(of).filter((value) => value !== null);
    return values.length === 0 ? null : values.reduce((a, b) => a + b, 0);
  };
  const count = (of: (item: EnergyItem) => number) => sum(of) ?? 0;

  // A gap within this time changes nothing.
  const gap = known
    .map(({ gap_from }) => (gap_from === null ? start : Date.parse(gap_from)))
    .reduce((a, b) => Math.min(a, b), start);
  let [lost, untraced, until] = [0, 0, start];
  for (const item of items) {
    const limits = limitsOf(item);
    if (item.device_replaced) lost += Math.max(limits.start - until, 0) + missingIn(item);
    else if (item.resets > 0 || item.implausible > 0) {
      const from = item.gap_from === null ? limits.start : Date.parse(item.gap_from);
      untraced += Math.max(limits.start - from, 0) + missingIn(item);
    }
    if (item.energy_until !== null) until = Date.parse(item.energy_until);
  }
  const [begun] = known;
  return {
    energy: {
      ...{ start: first.start, end: last.end, samples: count((item) => item.samples) },
      pv_wh: sum((item) => item.pv_wh),
      house_wh: sum((item) => item.house_wh),
      bought_wh: sum((item) => item.bought_wh),
      sold_wh: sum((item) => item.sold_wh),
      charged_wh: sum((item) => item.charged_wh),
      discharged_wh: sum((item) => item.discharged_wh),
      gap_from: gap < start ? new Date(gap).toISOString() : null,
      energy_until: known.length > 0 ? new Date(until).toISOString() : null,
      device_replaced: items.some((item) => item.device_replaced),
      resets: count((item) => item.resets),
      implausible: count((item) => item.implausible),
      has_data: items.some((item) => item.has_data),
    },
    before: start - gap,
    late: isFirst && begun ? limitsOf(begun).start - start + missingIn(begun) : 0,
    cut: Math.max(end - until, 0),
    ...{ lost, untraced },
    partial: AMOUNTS.filter(({ of }) => isMuch(unknownIn(items, of), end - start)).map(
      ({ name }) => name,
    ),
  };
}

function missingIn(item: EnergyItem): number {
  const { start, end } = limitsOf(item);
  return Math.max(end - start - item.samples * MINUTE_MS, 0);
}

/**
 * For how long an amount is not known although others are. Not if it was counted later, as after a gap of
 * this counter alone.
 */
function unknownIn(items: readonly EnergyItem[], of: (item: EnergyItem) => number | null): number {
  let [unknown, open] = [0, 0];
  /** When the first one of those ends that may be counted later. */
  let from: number | null = null;
  for (const item of items) {
    const { start, end } = limitsOf(item);
    if (of(item) === null) {
      if (!hasEnergy(item)) continue;
      open += end - start;
      from ??= end;
    } else {
      const isCounted = from !== null && item.gap_from !== null && Date.parse(item.gap_from) < from;
      if (!isCounted) unknown += open;
      [open, from] = [0, null];
    }
  }
  return unknown + open;
}

/**
 * The hours of a day that were over when they were fetched, and those of the other day up to the same time. `here`
 * is the day that is not over.
 * `text` says which ones they are: 0時～13時. `null` if there is none yet.
 */
export function sameHours(
  here: readonly EnergyItem[],
  there: readonly EnergyItem[],
  asked: number,
  timeZone: string,
): { here: EnergyItem[]; there: EnergyItem[]; text: string } | null {
  const over = here.filter((item) => limitsOf(item).end + SETTLED_AFTER_MS <= asked);
  const last = over.at(-1);
  if (!last) return null;
  if (!knowsZone(timeZone)) {
    // Nobody knows here what time it was at the home.
    return {
      here: over,
      there: there.slice(0, over.length),
      text: `初めの${withUnit(over.length, '時間')}`,
    };
  }
  // By the clock. Where it changes, one of the days has an hour more, and what is said tells how long they are.
  const latest = formatMinute(last.start, timeZone).padStart(5, '0');
  return {
    here: over,
    there: there.filter(({ start }) => formatMinute(start, timeZone).padStart(5, '0') <= latest),
    // The last hour ends at 24, and not at 0 of the next day.
    text: `${withUnit(0, '時')}～${withUnit(Number.parseInt(latest, 10) + 1, '時')}`,
  };
}

/** What is less than this share of the time makes no difference that anybody could see. */
const SMALL_PART = 0.01;
/** Of less than this, a percentage would make a lot of what is nearly nothing. */
const LEAST_WH = 1000;
const MOST_PERCENT = 200;

export interface Difference {
  readonly place: Key['place'] | null;
  readonly name: string;
  readonly here: string;
  readonly there: string;
  /** With its sign. {@link NONE} if there is none, or if it would mislead. Empty if a word stands for it in `unit`. */
  readonly difference: string;
  /** Written small after the difference if that is not in the unit of the table. */
  readonly unit: string | null;
  /** 「15%」 with its sign, where that means something. */
  readonly percent: string | null;
  /** The difference in words. */
  readonly words: string;
  /** Whether there is no difference for a reason that the notes give. */
  readonly isNoted: boolean;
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

/** How one speaks of the two that are compared, and of the part of them if that is not all. */
export interface Names {
  readonly here: string;
  readonly there: string;
}

/** What is there of the two, `null` if it is not there yet or cannot be compared. */
export interface Sides {
  readonly here: Side | null;
  readonly there: Side | null;
}

/** Compares two times. */
export function compareSides({ here, there }: Sides, names: Names): Comparison {
  const reasons =
    here && there ? [...obstacles(here, names.here, true), ...obstacles(there, names.there)] : [];
  const isComparable = here !== null && there !== null && reasons.length === 0;
  const isSameLength = !here || !there || isAlike(lengthOf(here), lengthOf(there));
  const partial = new Set([...(here?.partial ?? []), ...(there?.partial ?? [])]);
  /** What the notes say about some amounts: that they are not all of it. */
  const noted = [here, there].flatMap((side) => (side ? partlyKnown(side) : []));
  const unknown = (...from: string[]) => {
    const isNoted = reasons.length > 0 || from.some((name) => noted.includes(name));
    return isNoted ? { ...UNKNOWN, isNoted, words: `${UNKNOWN.words}。${SEE_NOTES}` } : UNKNOWN;
  };
  const notes = [
    ...reasons.map(({ text }) => text),
    ...(isComparable && !isSameLength
      ? [
          `期間の長さが違うため（${lengthText(lengthOf(here), lengthOf(there))}と${lengthText(lengthOf(there), lengthOf(here))}）、差にはその分も含まれています。`,
        ]
      : []),
    ...(here && there ? [partialText(here, names.here), partialText(there, names.there)] : []),
    ...(there ? doubtsOf(there.energy) : [])
      .filter((doubt) => !reasons.some(({ isHere, doubts }) => !isHere && doubts.includes(doubt)))
      .map((doubt) => `${names.there}：${DOUBTS[doubt]}`),
  ].filter((note) => note !== null);

  const amounts = AMOUNTS.map(({ place, name, of }): Difference => {
    const [a, b] = [here && of(here.energy), there && of(there.energy)];
    const [text, otherText] = [formatEnergy(a), formatEnergy(b)];
    const row = { place, name, here: text, there: otherText };
    if (!isComparable || partial.has(name) || a === null || b === null)
      return { ...row, ...unknown(name) };
    // Of what is shown, so that it can be checked.
    const difference = Number(text) - Number(otherText);
    const percent = Math.round(((a - b) / b) * 100);
    const isTelling =
      isSameLength &&
      b >= LEAST_WH &&
      Math.abs(percent) <= MOST_PERCENT &&
      percent !== 0 &&
      // There would be a percentage of something that is the same.
      text !== otherText;
    return {
      ...row,
      ...{ difference: signed(difference, 1), unit: null },
      percent: isTelling ? withUnit(signed(percent, 0), '%') : null,
      words: words(difference, withUnit(Math.abs(difference).toFixed(1), 'kWh')),
      isNoted: false,
    };
  });
  const shares = SHARES.map((share): Difference => {
    const [a, b] = [shareOf(here, share), shareOf(there, share)];
    const row = {
      ...{ place: null, name: share.name },
      ...{ here: a?.share ?? NONE, there: b?.share ?? NONE },
    };
    if (!isComparable || a === null || b === null) return { ...row, ...unknown(...share.from) };
    if (isNearlySame(a, b)) {
      const nearly = { difference: '', unit: NEARLY_SAME, percent: null, words: NEARLY_SAME };
      return { ...row, ...nearly, isNoted: false };
    }
    const difference = numberOf(a) - numberOf(b);
    return {
      ...row,
      ...{ difference: signed(difference, 0), unit: 'ポイント' },
      percent: null,
      words: words(difference, withUnit(Math.abs(difference), 'ポイント'), '高い', '低い'),
      isNoted: false,
    };
  });
  return { rows: [...amounts, ...shares], notes: [...new Set(notes)] };
}

interface Share {
  readonly name: string;
  readonly of: (energy: Energy) => Part | null;
  /** The amounts from which it follows. */
  readonly from: readonly string[];
}

const SUFFICIENCY: Share = { name: '自給率', of: sufficiencyIn, from: ['消費', '買電'] };
const SHARES = [
  SUFFICIENCY,
  { name: '自家消費率', of: consumptionIn, from: ['発電', '売電'] },
] satisfies Share[];

/** Without all of an amount, its share is not that of the time, and not even nearly. */
const shareOf = (side: Side | null, { of, from }: Share) =>
  side && !from.some((amount) => side.partial.includes(amount)) ? of(side.energy) : null;

const NEARLY_SAME = 'ほぼ同じ';

/** The number that is shown: 99 for 「99%以上」, and 1 for 「1%未満」. */
const numberOf = ({ share }: Part) => Number(piecesOf(share).number);

/**
 * Whether they are 「99%以上」 and 99% or 100%, or 「1%未満」 and 1% or 0%. Neither a difference of 0 points nor of a
 * whole one would be right then.
 */
function isNearlySame(a: Part, b: Part): boolean {
  const both = [numberOf(a), numberOf(b)];
  const isAtEnd = both.every((number) => number >= 99) || both.every((number) => number <= 1);
  return isAtEnd && a.share !== b.share && [a, b].some(({ share }) => piecesOf(share).limit);
}

/** 「自給率」 of some time, `null` if it is not known. */
export const sufficiencyOf = (side: Side | null) => shareOf(side, SUFFICIENCY);

/**
 * What has to be known to read the energy of some time right that is not compared with anything. `isAlone` says that
 * nothing else is spoken of in the same place.
 */
export function notesOnSide(side: Side, name: string, isAlone = false): string[] {
  if (!hasEnergy(side.energy)) return [];
  const reasons = obstacles(side, name);
  return [
    ...reasons.map(({ text }) => text),
    partialText(side, name),
    ...doubtsOf(side.energy)
      .filter((doubt) => !reasons.some(({ doubts }) => doubts.includes(doubt)))
      .map((doubt) => (isAlone ? DOUBTS[doubt] : `${name}：${DOUBTS[doubt]}`)),
  ].filter((note) => note !== null);
}

/** Whether the energy of some time is that of all of it, so that it can be compared with that of another time. */
export const isWhole = (side: Side) => obstacles(side, '').length === 0;

const UNKNOWN = {
  difference: NONE,
  unit: null,
  percent: null,
  words: '差は表示できません',
  isNoted: false,
};
const SEE_NOTES = '理由は表の下にあります';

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
  return isInDays
    ? withUnit(Math.round(length / DAY_MS), '日')
    : withUnit(Math.round(length / HOUR_MS), '時間');
}

/** Whether so much of some time could make a difference that somebody can see. */
const isMuch = (time: number, length: number) => time > Math.max(SMALL_PART * length, TOLERANCE_MS);
const isAlike = (length: number, other: number) =>
  Math.abs(length - other) <= SMALL_PART * Math.max(length, other);

interface Reason {
  readonly text: string;
  readonly isHere: boolean;
  /** What this says as well, so that it is not said twice. */
  readonly doubts: readonly Doubt[];
}

/** Why the energy of some time is not that of all of it, or more than that. */
function obstacles(side: Side, name: string, isHere = false): Reason[] {
  if (!hasEnergy(side.energy)) {
    return [{ text: `${name}の測定値はありません。`, isHere, doubts: [] }];
  }
  const reasons: [number, string, Doubt[]][] = [
    [side.before, `${name}の値には、その前に測定が途切れていた間の分も含まれています。`, []],
    [side.late, `${name}は途中から測定を始めました。`, []],
    [side.cut, `${name}は、終わりのほうの測定が途切れています。`, []],
    [
      side.lost,
      `${name}の値には、機器の交換で測定が途切れた間の分は含まれていません。`,
      ['replaced'],
    ],
    [
      side.untraced,
      `${name}の値は、測定が途切れている間の積算値が正しくないため、実際より少ない場合があります。`,
      ['reset', 'unreliable'],
    ],
  ];
  return reasons
    .filter(([time]) => isMuch(time, lengthOf(side)))
    .map(([, text, doubts]) => ({
      // Beside the totals of this period, it is said already.
      text: isHere && doubts.length > 0 ? 'この期間は、上の＊の理由で差を表示できません。' : text,
      ...{ isHere, doubts },
    }));
}

/** Which amounts are not all of it. */
export function partialText(side: Side, name: string): string | null {
  const some = partlyKnown(side);
  return some.length === 0 ? null : `${name}の${some.join('・')}は、一部の値が欠けています。`;
}

/** Of an amount that is not known at all, there is no value either. */
const partlyKnown = ({ energy, partial }: Side): string[] =>
  AMOUNTS.filter(({ name, of }) => partial.includes(name) && of(energy) !== null).map(
    ({ name }) => name,
  );

/** Above the two columns: how the period and the other one differ, as short as possible. */
export function columnNames(period: Period, other: Period, compare: Compare): [string, string] {
  const { kind } = period;
  const [here, there] = [partsOf(period.from), partsOf(other.from)];
  // A week can begin in another year than it ends.
  if (kind === 'week') {
    const { self } = KINDS.week;
    return [self, isFixed(compare) ? chosenName(other, period) : nameOf(other, period, compare)];
  }
  if (compare === 'year' || kind === 'year')
    return [withUnit(here.year, '年'), withUnit(there.year, '年')];
  if (isFixed(compare)) {
    const hasYear = here.year !== there.year;
    // Only within a month, the day alone tells them apart.
    if (hasYear || kind === 'month' || here.month !== there.month)
      return [dateText(period, hasYear), dateText(other, hasYear)];
  }
  return kind === 'day'
    ? [withUnit(here.day, '日'), withUnit(there.day, '日')]
    : [withUnit(here.month, '月'), withUnit(there.month, '月')];
}

const WEEKDAYS = '日月火水木金土';

/** 「1日～23日」: some days from the start of a period on. */
export function partText(kind: Kind, days: Days): string {
  const [from, to] = [partsOf(days.from), partsOf(addDays(days.to, -1))];
  if (kind === 'week') {
    const [first, final] = [WEEKDAYS[from.weekday], WEEKDAYS[to.weekday]];
    return first === final ? `${first}曜日` : `${first}曜日～${final}曜日`;
  }
  if (kind === 'month')
    return from.day === to.day
      ? withUnit(1, '日')
      : `${withUnit(1, '日')}～${withUnit(to.day, '日')}`;
  const dayText = (month: number, day: number) => `${withUnit(month, '月')}${withUnit(day, '日')}`;
  const day = dayText(to.month, to.day);
  return to.month === 1 && to.day === 1 ? day : `${dayText(1, 1)}～${day}`;
}

/** The other period with its dates. Its year is left out where it is that of the period above it. */
export function otherTitle(other: Period, period: Period, compare: Compare): string {
  const title = titleOf(other);
  const { year } = partsOf(other.from);
  const isClear =
    compare !== 'year' && period.kind !== 'year' && year === partsOf(period.from).year;
  return isClear ? title.replace(withUnit(year, '年'), '') : title;
}

/** The date of a period, as short as it can be: 「12月3日」. Of a week, that of its first day: 「11月30日の週」. */
function dateText({ kind, from }: Period, hasYear: boolean): string {
  const { year, month, day } = partsOf(from);
  const inYear = withUnit(year, '年');
  const inMonth = `${hasYear ? inYear : ''}${withUnit(month, '月')}`;
  const onDay = `${inMonth}${withUnit(day, '日')}`;
  return { day: onDay, week: `${onDay}の週`, month: inMonth, year: inYear, all: '' }[kind];
}

/** How one speaks of the other period: 「前月」, 「前年」, or 「12月3日」 and 「11月30日の週」 if it was chosen itself. */
export function nameOf(other: Period, period: Period, compare: Compare): string {
  const { kind } = period;
  if (isFixed(compare)) return chosenName(other, period);
  const choices = COMPARES[kind];
  return (choices.find(({ value }) => value === compare) ?? choices[0])?.short ?? '';
}

/** The other period by its date alone, if it was chosen itself. With its year if that is another one than beside it. */
export const chosenName = (other: Period, period: Period) =>
  dateText(other, yearText(other.from, period.from) !== '');

/** The longest one of these, so that there is room for all of them. */
export const longestNameOf = (kind: Kind) => dateText(periodOf(kind, '2026-12-28'), true);

/** What is before a date of the other period: 「前月」. If that was chosen itself, its name is a date as well. */
export const labelOf = (other: Period, period: Period, compare: Compare) =>
  isFixed(compare) ? '比較' : nameOf(other, period, compare);

/** 「2025年」 before a date of the other period if that is another year than beside it, and otherwise nothing. */
export function yearText(date: string, beside: string): string {
  const { year } = partsOf(date);
  return year === partsOf(beside).year ? '' : withUnit(year, '年');
}

/** The same with its dates, as short as they are clear: 「前月（11月）」, 「前年（2025年12月22日の週）」, 「比較（12月3日）」. */
export function paleName(other: Period, period: Period, compare: Compare): string {
  // Of a week, the beginning can be in the same year although it is that of the year before.
  const hasYear = compare === 'year' || yearText(other.from, period.from) !== '';
  // Where there is little room, the legend leaves out the date, and what is before it tells enough.
  return `${labelOf(other, period, compare)}（${dateText(other, hasYear)}）`;
}
