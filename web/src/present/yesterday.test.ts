import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../api/client';
import { energyOf } from '../test/server';
import { versus } from './yesterday';

const HOUR = 3_600_000;
const start = (day: string) => Date.parse(energyOf(day).start);
const [TODAY, YESTERDAY] = ['2026-12-24', '2026-12-23'];

/** Hours of a day from its beginning, each with the same energy, and nothing missing: as the server sends them. */
function hours(day: string, count: number, change: Partial<EnergyItem> = {}): EnergyItem[] {
  return Array.from({ length: count }, (_, index) => {
    const from = start(day) + index * HOUR;
    const [start_, end] = [from, from + HOUR].map((time) => new Date(time).toISOString());
    return energyOf(day, {
      ...{ start: start_ as string, end: end as string, energy_until: end as string },
      ...{ pv_wh: 100, house_wh: 300, bought_wh: 200, sold_wh: 0 },
      ...{ charged_wh: 50, discharged_wh: 50, has_data: true, samples: 60 },
      ...change,
    });
  });
}
/** Asked half an hour after so many hours. */
const part = (value: EnergyItem[] | null, count = 0) => ({
  ...{ value, hasFailed: false },
  time: value && start(TODAY) + (count + 0.5) * HOUR,
});
interface Setting {
  count?: number;
  firstDay?: string | null;
}
const compare = (
  here: EnergyItem[],
  there: EnergyItem[],
  { count = here.length - 1, firstDay = '2021-12-25' }: Setting = {},
) => versus(part(here, count), part(there), firstDay, TODAY, 'Asia/Tokyo');
/** With so many minutes missing in one of them. */
const lacking = (items: EnergyItem[], index: number, minutes: number) =>
  items.map((item, other) => (other === index ? { ...item, samples: 60 - minutes } : item));

describe('today and yesterday', () => {
  it('are compared up to the last full hour', () => {
    const result = compare(hours(TODAY, 14, { pv_wh: 200 }), hours(YESTERDAY, 24));
    expect(result?.hours).toBe('0時～13時');
    expect(result?.differences?.get('発電')).toMatchObject({ here: '2.6', there: '1.3' });
    expect(result?.differences?.get('発電')?.difference).toBe('+1.3');
    expect(result?.differences?.get('売電')?.difference).toBe('±0.0');
    expect(result?.notes).toEqual([]);
  });

  it('have no difference where something is missing on one of them', () => {
    const there = hours(YESTERDAY, 24).map((item, index) =>
      index < 3 || index > 6 ? item : { ...energyOf(YESTERDAY), start: item.start, end: item.end },
    );
    // What was used up to the end of these hours is only known together with what came later.
    const result = compare(hours(TODAY, 6), there);
    expect(result?.differences?.get('消費')).toMatchObject({ difference: '－', isNoted: true });
    expect(result?.notes.length).toBeGreaterThan(0);
  });

  it('are not compared before the first hour is over', () => {
    const result = compare(hours(TODAY, 1), hours(YESTERDAY, 24));
    expect(result).toEqual({ differences: null, hours: null, notes: [] });
  });

  it('are compared if some minutes are missing in the first hour, which is not the beginning', () => {
    const [here, there] = [hours(TODAY, 14), hours(YESTERDAY, 24)];
    for (const result of [
      compare(lacking(here, 0, 20), there),
      compare(here, lacking(there, 0, 20)),
      // As long as nobody knows the first day.
      compare(lacking(here, 0, 20), lacking(there, 0, 20), { firstDay: null }),
    ]) {
      expect(result?.notes).toEqual([]);
      expect(result?.differences?.get('発電')?.difference).toBe('±0.0');
    }
  });

  it('have no difference if the home began yesterday', () => {
    const nothing = energyOf(YESTERDAY);
    const there = lacking(hours(YESTERDAY, 24), 2, 25).map((item, index) =>
      index < 2 ? { ...nothing, start: item.start, end: item.end } : item,
    );
    const result = compare(hours(TODAY, 6), there, { firstDay: YESTERDAY });
    expect(result?.differences?.get('消費')).toMatchObject({ difference: '－', isNoted: true });
    expect(result?.notes).toEqual(['昨日（0時～5時）は途中から測定を始めました。']);
  });

  it('are not compared if there is no yesterday, because the home is new', () => {
    const none = hours(YESTERDAY, 24).map(({ start, end }) => ({
      ...energyOf(YESTERDAY),
      ...{ start, end },
    }));
    const today = hours(TODAY, 6);
    expect(compare(today, none, { firstDay: TODAY })).toBeNull();
    // Nothing was measured yesterday, but before that: this is a gap and not the beginning.
    expect(compare(today, none)?.notes).not.toEqual([]);
    // Until it is known which of both it is, nothing is said.
    expect(compare(today, none, { firstDay: null })).toEqual({
      ...{ differences: null, hours: null, notes: [] },
    });
  });

  it('say so if they cannot be fetched, and nothing while they are', () => {
    const none = { value: null, time: null, hasFailed: false };
    const notes = (there: typeof none) =>
      versus(none, there, '2021-12-25', TODAY, 'Asia/Tokyo')?.notes;
    expect(notes(none)).toEqual([]);
    expect(notes({ ...none, hasFailed: true })).toEqual([
      '昨日と比べる値を取得できません。自動でもう一度試します。',
    ]);
  });
});
