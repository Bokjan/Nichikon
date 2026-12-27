import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../api/client';
import { addDays } from '../format';
import { notesOnSide, sufficiencyOf } from '../history/compare';
import { energyOf } from '../test/server';
import { daysFor, recentOf } from './recent';

const TODAY = '2026-12-10';
/** Noon there. */
const NOW = Date.parse('2026-12-10T03:00:00Z');
const NONE = { value: null, time: null };
const KNOWN: Partial<EnergyItem> = {
  ...{ pv_wh: 1000, house_wh: 2000, bought_wh: 500, sold_wh: 0 },
  ...{ charged_wh: 0, discharged_wh: 0, has_data: true, samples: 1440 },
};

/** All days for a date as the server sends them, with what is different on some of them. */
function days(today = TODAY, change: Record<string, Partial<EnergyItem>> = {}): EnergyItem[] {
  const items: EnergyItem[] = [];
  const { from, to } = daysFor(today);
  for (let date = from; date < to; date = addDays(date, 1)) {
    const { end } = energyOf(date);
    items.push(
      energyOf(date, {
        ...KNOWN,
        energy_until: date === today ? new Date(NOW).toISOString() : end,
        ...change[date],
      }),
    );
  }
  return items;
}
const NO_DATA = energyOf(TODAY);
/** Without any data up to a date, and measured from the middle of that on. */
const newOn = (date: string) => {
  const change: Record<string, Partial<EnergyItem>> = { [date]: { samples: 720 } };
  const { from } = daysFor(TODAY);
  for (let day = from; day < date; day = addDays(day, 1)) {
    const { start, end, ...rest } = NO_DATA;
    change[day] = rest;
  }
  return change;
};
const FIRST = '2021-12-25';
const recent = (
  items: EnergyItem[],
  {
    totals = NONE,
    first = FIRST,
  }: { totals?: Parameters<typeof recentOf>[2]; first?: string } = {},
) => recentOf(items, NOW, totals, TODAY, first, 'Asia/Tokyo');

it('asks once for the last days and the month, which can begin before each other', () => {
  expect(daysFor('2026-12-10')).toMatchObject({ from: '2026-12-01', to: '2026-12-11' });
  expect(daysFor('2026-12-03')).toMatchObject({ from: '2026-11-27', to: '2026-12-04' });
  expect(daysFor('2026-12-07')).toMatchObject({ from: '2026-12-01', to: '2026-12-08' });
});

describe('the last days and the month', () => {
  it('end with today, and are added up', () => {
    const { week, yesterday, month, monthFrom } = recent(days());
    expect(week.map(({ date }) => date)).toEqual([
      ...['2026-12-04', '2026-12-05', '2026-12-06', '2026-12-07'],
      ...['2026-12-08', '2026-12-09', '2026-12-10'],
    ]);
    expect(month?.energy.house_wh).toBe(20_000);
    expect(monthFrom).toBe('2026-12-01');
    expect(sufficiencyOf(yesterday)?.share).toBe('75%');
    // That today is not over is not something that is missing.
    expect(month && notesOnSide(month, '今月')).toEqual([]);
  });

  it('do not count the days of the month before', () => {
    const { from, to } = daysFor('2026-12-03');
    expect([from, to]).toEqual(['2026-11-27', '2026-12-04']);
    const items = days('2026-12-03');
    const now = Date.parse('2026-12-03T03:00:00Z');
    const result = recentOf(items, now, NONE, '2026-12-03', FIRST, 'Asia/Tokyo');
    expect(result.month?.energy.house_wh).toBe(6000);
    expect(result.week).toHaveLength(7);
  });

  it('have the same values of today as its totals, if those are newer', () => {
    const items = days();
    const value = { ...(items.at(-1) as EnergyItem), house_wh: 2600, pv_wh: 1700 };
    const later = recent(items, { totals: { value, time: NOW + 60_000 } });
    expect(later.month?.energy.house_wh).toBe(20_600);
    expect(later.week.at(-1)?.item.pv_wh).toBe(1700);
    expect(later.time).toBe(NOW + 60_000);
    const earlier = recent(items, { totals: { value, time: NOW - 60_000 } });
    expect([earlier.month?.energy.house_wh, earlier.time]).toEqual([20_000, NOW]);
    // Just after midnight, those of the day before may still be there.
    const old = { value: { ...value, start: energyOf('2026-12-09').start }, time: NOW + 60_000 };
    expect(recent(items, { totals: old }).month?.energy.house_wh).toBe(20_000);
  });

  it('begin with the first record of a new home', () => {
    const { week, yesterday, month, monthFrom } = recent(days(TODAY, newOn('2026-12-08')), {
      first: '2026-12-08',
    });
    expect(week.map(({ isBefore }) => isBefore)).toEqual([
      ...[true, true, true, true, false, false, false],
    ]);
    expect(monthFrom).toBe('2026-12-08');
    expect(yesterday).not.toBeNull();
    expect(month?.energy.house_wh).toBe(6000);
    expect(month && notesOnSide(month, '今月')).toEqual(['今月は途中から測定を始めました。']);
  });

  it('do not begin with a day of which some hours are missing', () => {
    const some = { '2026-12-01': { samples: 900 }, '2026-12-09': { samples: 900 } };
    const { yesterday, month } = recent(days(TODAY, some));
    expect(month && notesOnSide(month, '今月')).toEqual([]);
    expect(yesterday && notesOnSide(yesterday, '昨日')).toEqual([]);
  });

  it('have no yesterday on its first day', () => {
    const { yesterday, month, monthFrom } = recent(days(TODAY, newOn(TODAY)), {
      first: TODAY,
    });
    expect(yesterday).toBeNull();
    expect(monthFrom).toBe(TODAY);
    expect(month?.energy.house_wh).toBe(2000);
  });

  it('do not take a day without values for one without energy', () => {
    const { start, end, ...rest } = NO_DATA;
    const { yesterday, week } = recent(days(TODAY, { '2026-12-09': rest }));
    expect(yesterday).not.toBeNull();
    expect(sufficiencyOf(yesterday)).toBeNull();
    expect(week.at(-2)?.item.house_wh).toBeNull();
  });
});
