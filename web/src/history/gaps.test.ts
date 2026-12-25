import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../api/client';
import { addDays } from '../format';
import { energyOf } from '../test/server';
import { gapNotes } from './gaps';
import { type Kind, periodOf } from './period';
import { rowsOf } from './rows';

const LATER = Date.parse('2027-02-01T03:00:00Z');
const FULL = { pv_wh: 1, has_data: true, samples: 1440 };
/** In Japan, at so many hours of a day of December. */
const at = (day: number, hour = 0) =>
  new Date(Date.parse('2026-11-30T15:00:00Z') + ((day - 1) * 24 + hour) * 3_600_000).toISOString();

/** The first days of December, of which some are different. `null` has no readings. */
function notes(
  count: number,
  changes: Record<number, Partial<EnergyItem> | null>,
  { asked = LATER, firstDay = '2021-12-25', kind = 'month' as Kind } = {},
) {
  const items = Array.from({ length: count }, (_, index) => {
    const day = index + 1;
    const change = changes[day];
    const date = addDays('2026-12-01', index);
    if (change === null) return energyOf(date);
    const until = new Date(Math.min(Date.parse(at(day + 1)), asked)).toISOString();
    return energyOf(date, { ...FULL, energy_until: until, ...change });
  });
  const rows = rowsOf(periodOf(kind, '2026-12-01'), items, asked, firstDay, 'Asia/Tokyo');
  return gapNotes(rows, 'day', 'この月', '日').map(({ text, hasMissing }) => [text, hasMissing]);
}

describe('a gap', () => {
  it('is one sentence, however many days it takes', () => {
    expect(notes(31, {})).toEqual([]);
    const gap = { 4: { energy_until: at(4, 10) }, 5: null, 6: null, 7: null };
    expect(notes(31, { ...gap, 8: { gap_from: at(4, 10) } })).toEqual([
      ['4日の途中から8日の途中まで測定が途切れました。その間の分は8日の分に含まれています。', true],
    ]);
  });

  it('can be only over midnight, without a day that has nothing', () => {
    expect(notes(31, { 4: { energy_until: at(4, 22) }, 5: { gap_from: at(4, 22) } })).toEqual([
      [
        '4日の途中から5日の途中まで測定が途切れました。その間の分は5日の分に含まれています。',
        false,
      ],
    ]);
  });

  it('can begin with a day', () => {
    expect(notes(31, { 5: null, 6: { gap_from: at(5) } })).toEqual([
      ['5日から6日の途中まで測定が途切れました。その間の分は6日の分に含まれています。', true],
    ]);
  });

  it('within a single day is seen nowhere', () => {
    expect(notes(31, { 4: { samples: 700 } })).toEqual([]);
  });

  it('says nothing about its energy if another device was there afterwards', () => {
    const gap = { 4: { energy_until: at(4, 10) }, 5: null, 6: { device_replaced: true } };
    expect(notes(31, gap)).toEqual([['4日の途中から6日の途中まで測定が途切れました。', true]]);
  });

  it('from before the period is described if there are days without anything', () => {
    const gap = { gap_from: '2026-11-20T00:00:00Z' };
    expect(notes(31, { 1: null, 2: null, 3: gap })).toEqual([
      [
        'この月より前から3日の途中まで測定が途切れました。その間の分は3日の分に含まれています。',
        true,
      ],
    ]);
    // The totals say that.
    expect(notes(31, { 1: gap })).toEqual([]);
    // Up to the end of the month before, everything was there.
    expect(notes(31, { 1: null, 2: { gap_from: at(1) } })[0]?.[0]).toMatch(/^1日から2日の途中まで/);
  });

  it('to the end of the period is as well', () => {
    const start = { 29: { energy_until: at(29, 10) } };
    expect(notes(31, { ...start, 30: null, 31: null })).toEqual([
      ['29日の途中からこの月の終わりまで測定が途切れました。', true],
    ]);
    expect(notes(31, { 31: { energy_until: at(31, 10) } })).toEqual([]);
  });

  it('can still go on', () => {
    const asked = Date.parse(at(6, 12));
    const start = { 4: { energy_until: at(4, 10) }, 5: null, 6: null };
    expect(notes(6, start, { asked })).toEqual([['4日の途中から測定が途切れています。', true]]);
    expect(notes(6, { 6: { energy_until: at(6, 8) } }, { asked })).toEqual([]);
  });

  it('is none before the first record', () => {
    const rows = { 1: null, 2: null, 3: { samples: 100 }, 5: null, 6: { gap_from: at(5) } };
    expect(notes(31, rows, { firstDay: '2026-12-03' }).map(([text]) => text)).toEqual([
      expect.stringMatching(/^5日から6日の途中まで/),
    ]);
  });

  it('can be one of the energy only', () => {
    const readings = { ...FULL, pv_wh: null, energy_until: null };
    expect(notes(31, { 5: readings, 6: { gap_from: at(5) } })).toEqual([
      ['5日から6日の途中まで電力量が分かりません。その間の分は6日の分に含まれています。', true],
    ]);
  });
});

describe('several gaps', () => {
  const over = (...days: number[]) =>
    Object.fromEntries(
      days.flatMap((day) => [
        [day, { energy_until: at(day, 22) }],
        [day + 1, { gap_from: at(day, 22) }],
      ]),
    );

  it('are described one by one, up to three', () => {
    expect(notes(31, over(4, 10, 20)).map(([text]) => String(text).slice(0, 6))).toEqual([
      ...['4日の途中か', '10日の途中', '20日の途中'],
    ]);
    expect(notes(31, over(4, 10, 20, 25))).toEqual([
      [
        '測定が途切れた期間が 4 回あります。その間の分は、次に測定できた日の分に含まれています。',
        false,
      ],
    ]);
  });

  it('do not say where the energy is if that is lost for one of them', () => {
    const lost = { ...over(4, 10, 20, 25), 5: null, 6: { device_replaced: true } };
    expect(notes(31, lost)).toEqual([['測定が途切れた期間が 4 回あります。', true]]);
  });

  it('can follow each other within a day', () => {
    const both = { ...over(4), 5: { gap_from: at(4, 22), energy_until: at(5, 22) } };
    expect(notes(31, { ...both, 6: { gap_from: at(5, 22) } })).toHaveLength(2);
  });
});
