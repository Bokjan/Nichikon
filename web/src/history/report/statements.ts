import type { EnergyItem, Summary } from '../../api/client';
import { AMOUNTS } from '../../energy/columns';
import { TOLERANCE_MS } from '../../energy/power';
import { selfSufficiency } from '../../energy/shares';
import { formatDay, formatEnergy, NONE, partsOf, withUnit } from '../../format';
import { isWhole, notesOnSide, partialText, type Side, sideOf, sufficiencyOf } from '../compare';
import { LEAST_DAYS } from '../details/average';
import { longText } from '../details/capacity';
import { shareText, sourceOf } from '../details/split';
import { COUNTED, type Unusual } from '../events';
import { hasEnergy } from '../notes';
import { type Days, KINDS, type Period } from '../period';
import type { Row } from '../rows';

/*
 * What a report says of its numbers. Every sentence follows from a rule here: neutral, and never more than what has
 * been measured can support.
 */

const MINUTE_MS = 60_000;
const kwh = (value: number | null) => withUnit(formatEnergy(value), 'kWh');
/** What is shown as 0.0 is nothing. */
const isNone = (value: number) => Number(formatEnergy(value)) === 0;

/** The days of a month or a year as one, and what is not known at its limits. */
export function wholeOf(days: readonly EnergyItem[], { from, to }: Days, firstDay: string | null) {
  return sideOf(days, firstDay !== null && from <= firstDay && firstDay < to);
}

/** How one speaks of the time a year before: 「前年の11月」, 「前年」. */
export const yearAgoName = ({ kind, from }: Period) =>
  kind === 'month' ? `前年の${withUnit(partsOf(from).month, '月')}` : '前年';

/** 「12月24日（木）」 if the first record was after the start of the period, and `null` otherwise. */
export function beginningOf(
  whole: Side,
  { from, to }: Days,
  firstDay: string | null,
): string | null {
  if (firstDay === null || firstDay < from || firstDay >= to) return null;
  return whole.late > TOLERANCE_MS ? formatDay(firstDay) : null;
}

export interface Conclusion {
  /** The main sentence. Its number is set off from the rest. */
  readonly start: string;
  readonly number: string | null;
  readonly end: string;
  /** What is said below it. */
  readonly details: readonly string[];
}

interface Known {
  readonly period: Period;
  readonly energy: EnergyItem;
  /** The same from its days, which know what is missing. */
  readonly whole: Side;
  readonly yearAgo: Side | null;
  /** When the first reading was, if that was within the period. */
  readonly beginning: string | null;
}

/** What the report begins with: which part of the used energy was not bought. */
export function conclusionOf({ period, energy, whole, yearAgo, beginning }: Known): Conclusion {
  const { house_wh: used, bought_wh: bought } = energy;
  const from = beginning === null ? '' : `${withUnit(beginning, 'から')}の`;
  const isAll = isWhole(whole);
  const hasPart = whole.partial.some((name) => name === '消費' || name === '買電');
  if (used === null || bought === null || hasPart) {
    const what = used === null || bought === null ? 'の値がない' : 'の一部が分からない';
    return {
      ...{ start: '自給率は分かりません。', number: null, end: '' },
      details: [`消費か買電${what}ため、計算できません。`],
    };
  }
  /** What is said of the time a year ago is only right beside something of the same length. */
  const share = isAll && yearAgo && isWhole(yearAgo) ? sufficiencyOf(yearAgo) : null;
  const more = [
    ...(share === null
      ? []
      : [`${yearAgoName(period)}の自給率は${withUnit(shareText(share), 'でした。')}`]),
    // Of a beginning, the sentence itself speaks.
    ...(isAll || beginning !== null
      ? []
      : ['電力量は実際と異なることがあります。理由は「電力量」の＊にあります。']),
  ];
  const { parts, problem } = sourceOf(energy);
  if (problem === 'nothing' || parts === null) {
    return {
      ...{ start: `${from}消費はありませんでした。`, number: null, end: '' },
      details: [
        isNone(bought) ? '買電もありませんでした。' : `買電は${kwh(bought)}でした。`,
        ...more,
      ],
    };
  }
  const amounts = `${from}消費${kwh(used)}`;
  if (parts.own.percent === 0) {
    const isMore = problem === 'more_bought' && formatEnergy(used) !== formatEnergy(bought);
    return {
      start: isMore
        ? '買った電気が、使った電気より多くなりました。'
        : '使った電気と同じ量を買いました。',
      ...{ number: null, end: '' },
      details: [
        `${amounts}に対し、買電は${kwh(bought)}でした。`,
        ...(isMore ? ['買電には、蓄電池への充電などに使った分も含まれています。'] : []),
        ...more,
      ],
    };
  }
  if (parts.own.percent === 100) {
    return {
      ...{ start: '使った電気のすべてを、買わずにまかないました。', number: null, end: '' },
      details: [`${from}消費は${kwh(used)}で、買電はありませんでした。`, ...more],
    };
  }
  return {
    ...{ start: '使った電気の', number: parts.own.share, end: 'を、買わずにまかないました。' },
    details: [`${amounts}のうち、買電は${kwh(bought)}でした。`, ...more],
  };
}

/** What stands in place of a value that would be compared wrongly. The reason is below the table. */
export const NOT_COMPARED = `${NONE}※`;

export interface Column {
  readonly period: Period;
  readonly name: string;
  /** In the order of `AMOUNTS`, as they are shown. */
  readonly values: readonly string[];
}

/** Something of another time, whose days may not be there. */
interface Other {
  readonly period: Period;
  readonly name: string;
  readonly side: Side | null;
}

/**
 * The amounts of other times beside those of the report. As in the history: if the energy of one of the two is not
 * that of all of its time, there is nothing to compare, and a note says why. Of a time without any, there is no
 * column.
 */
export function columnsOf(
  { self, whole }: { self: string; whole: Side },
  others: readonly Other[],
): { columns: Column[]; notes: string[] } {
  const known = others.flatMap(({ period, name, side }) =>
    side && hasEnergy(side.energy) ? [{ period, name, side }] : [],
  );
  const isComparable = isWhole(whole);
  const columns = known.map(({ period, name, side }): Column => {
    const isSideWhole = isComparable && isWhole(side);
    const values = AMOUNTS.map((amount) => {
      const isPartial = [whole, side].some((one) => one.partial.includes(amount.name));
      return isSideWhole && !isPartial ? formatEnergy(amount.of(side.energy)) : NOT_COMPARED;
    });
    return { period, name, values };
  });
  if (columns.length === 0) return { columns, notes: [] };
  const reason = `${self}の値は、上の＊の理由でほかの${self === KINDS.year.self ? '年' : '月'}と比べられません。`;
  return {
    columns,
    notes: isComparable ? known.flatMap(({ name, side }) => notesOnSide(side, name)) : [reason],
  };
}

/** What is to be known about the amounts of the report beside what the history says of its totals. */
export function notesOnWhole(whole: Side, self: string): string[] {
  const text = partialText(whole, self);
  return text === null ? [] : [text];
}

/** A day, or a month of a year, of which the energy is completely known and was not before the first record. */
export const isKnown = ({ item, marks, isBefore, isOpen }: Row) =>
  hasEnergy(item) && marks.length === 0 && !isBefore && !isOpen;

/** From this share on, a day has a mark. Discharging always takes a little from the grid, so 100 % is rare. */
export const MOSTLY_PERCENT = 90;

/** 「自給率」 of a day or a month, as it is shown everywhere else, without its unit. */
export const shareOf = ({ item }: Row): number | null => {
  const share = selfSufficiency(item);
  return share === null ? null : Math.round(share);
};

export const isMostlyOwn = (row: Row) => (shareOf(row) ?? 0) >= MOSTLY_PERCENT;

export interface Highest {
  readonly text: string;
  /** Those that have it. As they are shown, since a difference that nobody can see is none. */
  readonly rows: readonly Row[];
}

type Read = (row: Row) => number | null;

/** The highest of an amount among some rows. `null` if there was nothing at all. */
export function highestAmount(rows: readonly Row[], of: (item: EnergyItem) => number | null) {
  const most = extreme(rows, ({ item }) => of(item), formatEnergy, 1);
  return most && Number(most.text) > 0 ? { ...most, text: kwhText(most.text) } : null;
}

const kwhText = (text: string) => withUnit(text, 'kWh');

/** The highest or the lowest self-sufficiency among some rows. */
export function extremeShare(rows: readonly Row[], sign: 1 | -1) {
  const found = extreme(rows, shareOf, String, sign);
  return found && { ...found, text: withUnit(found.text, '%') };
}

function extreme(
  rows: readonly Row[],
  read: Read,
  write: (value: number) => string,
  sign: 1 | -1,
): Highest | null {
  const values = rows.map(read).filter((value) => value !== null);
  if (values.length === 0) return null;
  const text = write(Math.max(...values.map((value) => value * sign)) * sign);
  const isIt = (value: number | null) => value !== null && write(value) === text;
  return { text, rows: rows.filter((row) => isIt(read(row))) };
}

/** With fewer months, the best and the worst one of a year say nothing. */
const LEAST_MONTHS = 3;
export const LEAST = { day: LEAST_DAYS, month: LEAST_MONTHS } as const;

/** Why there are no records. `null` if there are. */
export function tooFewText(count: number, unit: 'day' | 'month'): string | null {
  const least = withUnit(LEAST[unit], unit === 'day' ? '日' : 'か月');
  if (count >= LEAST[unit]) return null;
  const what = unit === 'day' ? '日' : '月';
  return `電力量が正確に分かる${what}が${least}に満たないため、表示できません。`;
}

/** Of how many days or months nobody knows all of the energy, so that they are left out of the records. */
export function leftOutText(rows: readonly Row[], unit: 'day' | 'month'): string | null {
  const count = rows.filter((row) => !row.isBefore && !isKnown(row)).length;
  if (count === 0) return null;
  const text = withUnit(count, unit === 'day' ? '日' : 'か月');
  return `電力量が正確に分からない${unit === 'day' ? '日' : '月'}（${text}）は除いています。`;
}

/** For how many minutes there is no reading. */
export const missingMinutes = ({ energy, expected_samples }: Summary) =>
  Math.max(expected_samples - energy.samples, 0);

const TOLERATED = TOLERANCE_MS / MINUTE_MS;

/** How long nothing was measured, `null` if that was not long enough to matter. */
export function missingText(summary: Summary): string | null {
  const minutes = missingMinutes(summary);
  return minutes > TOLERATED ? longText(minutes) : null;
}

/** The days or months in which more than a moment is missing, but not what was before the first record. */
export const lacksReadings = ({ item, isBefore, marks }: Row): boolean => {
  if (isBefore || marks.includes('lacks_start')) return false;
  const length = (Date.parse(item.end) - Date.parse(item.start)) / MINUTE_MS;
  return length - item.samples > TOLERATED;
};

/**
 * That there was no fault, no restraint and no time without the grid, as far as that is known. `null` if there was all
 * of it. If anything is missing, or from before the first record, this is only about what was measured.
 *
 * Whether the grid was there is only counted if the device says so. Readings from before that was read have neither
 * this nor the state of health, so without that nothing is said.
 */
export function absentText(
  all: readonly Unusual[],
  summary: Summary,
  rows: readonly Row[],
  isNew: boolean,
): string | null {
  const knowsGrid = rows.every(({ item }) => !item.has_data || item.health_last !== null);
  const names = (['fault', 'restraint', 'islanded'] as const)
    .filter((kind) => all.every((one) => one.kind !== kind) && (kind !== 'islanded' || knowsGrid))
    .map((kind) => COUNTED[kind]);
  if (names.length === 0 || summary.energy.samples === 0) return null;
  const isAll = missingText(summary) === null && !isNew;
  return `${isAll ? '' : '測定できた時間内では、'}${names.join('、')}はありませんでした。`;
}

/** 「測定できた時間は、この月の99%以上です。」 */
export function measuredText(
  { energy, expected_samples }: Summary,
  self: string,
  beginning: string | null,
): string | null {
  if (expected_samples <= 0) return null;
  const share = shareText(Math.min((energy.samples / expected_samples) * 100, 100));
  const of = beginning === null ? `${self}の` : `${beginning}に始めてからの`;
  return `測定できた時間は、${of}${withUnit(share, 'です。')}`;
}
