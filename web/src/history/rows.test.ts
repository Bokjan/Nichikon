import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../api/client';
import { addMonths } from '../format';
import { energyOf } from '../test/server';
import { addressOf, type Kind, periodOf } from './period';
import { addressBehind, isMissing, namesOf, rowsOf, runsOf } from './rows';

const TOKYO = 'Asia/Tokyo';
const LATER = Date.parse('2026-12-24T03:00:00Z');
const KNOWN = { pv_wh: 1, has_data: true, samples: 1e6 };
/** Years from 2000 on, of which these have data. */
const years = (...known: number[]): EnergyItem[] =>
  Array.from({ length: 27 }, (_, index) => {
    const [from, to] = [index, index + 1].map((n) => addMonths('2000-01-01', 12 * n)) as [
      string,
      string,
    ];
    const energy = known.includes(2000 + index) ? { ...KNOWN, energy_until: null } : {};
    const item = energyOf(from, energy, 9, to);
    return { ...item, energy_until: item.has_data ? item.end : null };
  });

describe('the rows of all of the time', () => {
  const names = (items: EnergyItem[]) =>
    rowsOf(periodOf('all', '2026-12-24'), items, LATER, '2021-12-25', TOKYO).map(
      ({ date }) => date,
    );

  it('begin with the first year with data, and leave out none after it', () => {
    expect(names(years(2021, 2022, 2025))).toEqual([
      ...['2021-01-01', '2022-01-01', '2023-01-01', '2024-01-01', '2025-01-01', '2026-01-01'],
    ]);
    expect(names(years())).toEqual([]);
  });

  it('know that the first one has no beginning', () => {
    const items = years(2021, 2022).map((item) => ({ ...item, samples: 5 }));
    const rows = rowsOf(periodOf('all', '2026-12-24'), items, LATER, null, TOKYO);
    expect(rows[0]?.marks).toContain('lacks_start');
    expect(rows[1]?.marks).not.toContain('lacks_start');
  });
});

it('begin with the first day where nothing was before, and only there', () => {
  const day = energyOf('2026-12-01', { ...KNOWN, samples: 600, energy_until: '2026-12-01T15:00Z' });
  const marks = (firstDay: string | null) =>
    rowsOf(periodOf('month', '2026-12-10'), [day], LATER, firstDay, TOKYO)[0]?.marks;
  expect(marks('2026-12-01')).toEqual(['lacks_start']);
  expect(marks('2026-11-30')).toEqual([]);
  expect(marks(null)).toEqual([]);
});

describe('rows before the first record', () => {
  /** Of December, from the 3rd on. */
  const areBefore = (firstDay: string | null, third: Partial<EnergyItem> = {}) =>
    rowsOf(
      periodOf('month', '2026-12-10'),
      [{}, {}, { ...KNOWN, ...third }, {}].map((change) => energyOf('2026-12-01', change)),
      LATER,
      firstDay,
      TOKYO,
    ).map(({ isBefore }) => isBefore);

  it('are not missing, but only those', () => {
    expect(areBefore('2026-12-03')).toEqual([true, true, false, false]);
    expect(areBefore('2026-12-03', { device_replaced: true })).toEqual([true, true, false, false]);
    expect(areBefore('2026-11-20')).toEqual([false, false, false, false]);
  });

  it('are known by the first reading as long as nobody knows the first day', () => {
    expect(areBefore(null)).toEqual([true, true, false, false]);
    const gap_from = '2026-11-20T00:00:00Z';
    expect(areBefore(null, { gap_from })).toEqual([false, false, false, false]);
    expect(areBefore(null, { device_replaced: true })).toEqual([false, false, false, false]);
  });
});

describe('the names of rows', () => {
  it('are short where several are beside each other', () => {
    const items = Array.from({ length: 9 }, (_, index) =>
      energyOf('2026-12-01', [0, 2, 3, 4, 8].includes(index) ? {} : KNOWN),
    );
    const rows = rowsOf(periodOf('month', '2026-12-10'), items, LATER, '2021-12-25', TOKYO);
    expect(namesOf(rows, 'day', isMissing)).toBe('1日、3日～5日、9日');
    expect(namesOf(rows, 'day', () => false)).toBe('');
    expect(namesOf(rows, 'day', () => true)).toBe('1日～9日');
    expect(namesOf(rows, 'day', isMissing, 3)).toBe('1日、3日～5日、9日');
    expect(namesOf(rows, 'day', isMissing, 2)).toBe('1日、3日～5日など');
    // Each of them leads to where it begins.
    expect(runsOf(rows, 'day', isMissing).map(({ name, first }) => [name, first.date])).toEqual([
      ['1日', '2026-12-01'],
      ['3日～5日', '2026-12-03'],
      ['9日', '2026-12-09'],
    ]);
  });
});

describe('what is behind a row', () => {
  const LIMITS = { first: '2021-12-25', today: '2026-12-24' };
  const behind = (kind: Kind, chosen: string, date: string, limits = LIMITS) =>
    addressBehind(periodOf(kind, chosen), date, (choice) => addressOf(7, choice), limits)?.replace(
      '/sites/7/history/',
      '',
    );

  it('is a shorter period, in which the chosen day stays the same', () => {
    expect(behind('month', '2026-12-24', '2026-12-03')).toBe('day/2026-12-03');
    expect(behind('year', '2024-01-31', '2024-02-01')).toBe('month/2024-02-29');
    expect(behind('all', '2026-03-10', '2024-01-01')).toBe('year/2024-03-10');
  });

  it('is within the limits', () => {
    expect(behind('year', '2021-12-26', '2021-12-01')).toBe('month/2021-12-26');
    expect(behind('year', '2021-12-05', '2021-12-01')).toBe('month/2021-12-25');
    expect(behind('all', '2026-12-24', '2021-01-01')).toBe('year/2021-12-25');
    expect(behind('year', '2026-08-31', '2026-12-01')).toBe('month/2026-12-24');
  });

  it('is nothing before the first record and after the present day', () => {
    expect(behind('year', '2021-12-26', '2021-11-01')).toBeUndefined();
    expect(behind('month', '2021-12-26', '2021-12-24')).toBeUndefined();
    expect(behind('month', '2021-12-26', '2021-12-25')).toBeDefined();
    expect(behind('month', '2026-12-24', '2026-12-25')).toBeUndefined();
    expect(behind('month', '2026-12-24', '2026-12-24')).toBeDefined();
    // An hour has nothing of its own.
    expect(behind('day', '2026-12-24', '2026-12-24')).toBeUndefined();
  });
});
