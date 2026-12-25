import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../api/client';
import { energyOf } from '../test/server';
import { versus } from './yesterday';

const HOUR = 3_600_000;
const start = (day: string) => Date.parse(energyOf(day).start);
const [TODAY, YESTERDAY] = ['2026-12-24', '2026-12-23'];

/** Hours of a day from its beginning, each with the same energy, and nothing missing. */
function hours(day: string, count: number, change: Partial<EnergyItem> = {}): EnergyItem[] {
  return Array.from({ length: count }, (_, index) => {
    const from = start(day) + index * HOUR;
    const [start_, end] = [from, from + HOUR].map((time) => new Date(time).toISOString());
    return energyOf(day, {
      ...{ start: start_ as string, end: end as string, energy_until: end as string },
      ...{ pv_wh: 100, house_wh: 300, bought_wh: 200, sold_wh: 0 },
      ...{ charged_wh: 50, discharged_wh: 50, has_data: true, samples: 60 },
      gap_from: new Date(from - 60_000).toISOString(),
      ...change,
    });
  });
}
/** Asked half an hour after so many hours. */
const part = (value: EnergyItem[] | null, count = 0) => ({
  ...{ value, hasFailed: false },
  time: value && start(TODAY) + (count + 0.5) * HOUR,
});
const compare = (here: EnergyItem[], there: EnergyItem[], count = here.length - 1) =>
  versus(part(here, count), part(there), 'Asia/Tokyo');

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

  it('are not compared if there is no yesterday, because the home is new', () => {
    const none = hours(YESTERDAY, 24).map(({ start, end }) => ({
      ...energyOf(YESTERDAY),
      ...{ start, end },
    }));
    const [first, ...rest] = hours(TODAY, 6) as [EnergyItem, ...EnergyItem[]];
    expect(compare([{ ...first, gap_from: null }, ...rest], none)).toBeNull();
    // Nothing was measured yesterday, but before that: this is a gap and not the beginning.
    expect(compare([first, ...rest], none)?.notes).not.toEqual([]);
  });

  it('say so if they cannot be fetched, and nothing while they are', () => {
    const none = { value: null, time: null, hasFailed: false };
    expect(versus(none, none, 'Asia/Tokyo')?.notes).toEqual([]);
    expect(versus(none, { ...none, hasFailed: true }, 'Asia/Tokyo')?.notes).toEqual([
      '昨日と比べる値を取得できません。自動でもう一度試します。',
    ]);
  });
});
