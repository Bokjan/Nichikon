import { withUnit } from '../format';
import { includesGap } from './notes';
import type { Unit } from './period';
import { isMissing, type Row, shortNameOf } from './rows';

/** Some time without measurements that is seen in the bars. */
interface Gap {
  /** The rows in which it began and ended, or the first and the last one in which it was. */
  readonly first: number;
  last: number;
  /** Where in the first one: in the middle, or before anything that is shown. */
  readonly start: 'within' | 'at' | 'before';
  /** Whether there was a measurement after it, and whether that has the energy. */
  isOver: boolean;
  isCounted: boolean;
  /** Whether there are rows without anything, which are hatched. */
  hasMissing: boolean;
  /** Whether there were readings, but none of the energy. */
  hasReadings: boolean;
}

export function gapsIn(rows: readonly Row[]): Gap[] {
  const gaps: Gap[] = [];
  let gap: Gap | null = null;
  const begin = (first: number, start: Gap['start']): Gap => {
    const flags = { isOver: false, isCounted: false, hasMissing: false, hasReadings: false };
    const gap = { first, last: first, start, ...flags };
    gaps.push(gap);
    return gap;
  };
  rows.forEach((row, index) => {
    if (row.isBefore) return;
    const isCounted = row.marks.includes('includes_gap');
    if (isMissing(row)) {
      gap ??= begin(index, startsBefore(rows, index) ? 'before' : 'at');
      gap.last = index;
      gap.hasMissing = true;
      gap.hasReadings ||= row.item.has_data;
      return;
    }
    if (isCounted) gap ??= begin(index, 'before');
    if (gap) Object.assign(gap, { last: index, isOver: true, isCounted });
    gap = row.marks.includes('lacks_end') ? begin(index, 'within') : null;
  });
  return gaps;
}

/** Whether what the next measurement has goes back to before the first row. */
function startsBefore(rows: readonly Row[], index: number): boolean {
  const next = rows.slice(index).find((row) => !isMissing(row));
  const start = rows[0]?.item.start;
  if (!next || start === undefined) return false;
  return includesGap({ ...next.item, start });
}

/** So many of them are each described. */
const MOST = 3;

export interface GapNote {
  readonly text: string;
  readonly hasMissing: boolean;
}

/**
 * What to say of the gaps below the bars, one sentence for each. What only takes something from the start or
 * the end of the period is said beside the totals. `self` is how one speaks of the period.
 */
export function gapNotes(rows: readonly Row[], unit: Unit, self: string, it: string): GapNote[] {
  const nameOf = (index: number) => {
    const row = rows[index];
    return row ? shortNameOf(row, unit) : '';
  };
  const gaps = gapsIn(rows).filter(
    ({ start, isOver, hasMissing }) => hasMissing || (isOver && start !== 'before'),
  );
  if (gaps.length > MOST) {
    const isCounted = gaps.every((gap) => gap.isCounted);
    return [
      {
        text: `測定が途切れた期間が ${withUnit(gaps.length, '回')}あります。${isCounted ? `その間の分は、次に測定できた${it}の分に含まれています。` : ''}`,
        hasMissing: gaps.some(({ hasMissing }) => hasMissing),
      },
    ];
  }
  return gaps.map(({ first, last, start, isOver, isCounted, hasMissing, hasReadings }) => {
    const from = {
      within: `${nameOf(first)}の途中から`,
      // Of an hour, only its beginning.
      at: `${rows[first]?.hour?.from ?? nameOf(first)}から`,
      before: `${self}より前から`,
    }[start];
    const isOngoing = !isOver && rows.at(-1)?.isOpen === true;
    const to = isOver ? `${nameOf(last)}の途中まで` : isOngoing ? '' : `${self}の終わりまで`;
    const what = hasReadings
      ? '電力量が分かりません。'
      : isOngoing
        ? '測定が途切れています。'
        : '測定が途切れました。';
    const where = isCounted ? `その間の分は${nameOf(last)}の分に含まれています。` : '';
    return { text: `${from}${to}${what}${where}`, hasMissing };
  });
}
