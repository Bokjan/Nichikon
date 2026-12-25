import { describe, expect, it } from 'vitest';
import { periodOf } from '../period';
import {
  beside,
  changesUntil,
  hasReport,
  newReports,
  readReport,
  reportAddress,
} from './reportPeriod';

const LIMITS = { first: '2024-12-24', today: '2026-12-24' };
const month = (date: string) => periodOf('month', date);
const year = (date: string) => periodOf('year', date);

describe('the address', () => {
  it('has a month or a year, and nothing else', () => {
    expect(readReport('2026-11')).toEqual(month('2026-11-01'));
    expect(readReport('2024-02')).toMatchObject({ from: '2024-02-01', to: '2024-03-01' });
    expect(readReport('2026')).toEqual(year('2026-01-01'));
    const wrong = ['2026-13', '2026-00', '2026-1', '26', '2026-11-01', '0026', '', 'x', undefined];
    expect(wrong.map(readReport)).toEqual(wrong.map(() => null));
  });

  it('is the one that is read', () => {
    for (const period of [month('2026-11-05'), year('2026-11-05')]) {
      const address = reportAddress(7, period);
      expect(address).toMatch(/^\/sites\/7\/history\/report\/2026(-11)?$/);
      expect(readReport(address.split('/').at(-1))).toMatchObject({
        kind: period.kind,
        from: period.from,
      });
    }
  });
});

describe('there is a report', () => {
  it('of a month or a year that is over and has records', () => {
    const has = (kind: Parameters<typeof periodOf>[0], date: string) =>
      hasReport(periodOf(kind, date), LIMITS);
    expect([has('month', '2026-11-01'), has('month', '2026-12-01')]).toEqual([true, false]);
    expect([has('year', '2025-01-01'), has('year', '2026-01-01')]).toEqual([true, false]);
    // The first record was in the middle of it.
    expect([has('month', '2024-12-01'), has('month', '2024-11-01')]).toEqual([true, false]);
    expect([has('year', '2024-01-01'), has('year', '2023-01-01')]).toEqual([true, false]);
    expect([has('day', '2026-11-01'), has('week', '2026-11-01'), has('all', '')]).toEqual([
      ...[false, false, false],
    ]);
  });

  it('from the first day after its end', () => {
    const on = (today: string) => hasReport(month('2026-11-01'), { ...LIMITS, today });
    expect([on('2026-11-30'), on('2026-12-01')]).toEqual([false, true]);
  });

  it('before and after it, up to the limits', () => {
    expect(beside(month('2026-01-01'), -1, LIMITS)?.from).toBe('2025-12-01');
    expect(beside(month('2026-10-01'), 1, LIMITS)?.from).toBe('2026-11-01');
    expect(beside(month('2026-11-01'), 1, LIMITS)).toBeNull();
    expect(beside(month('2024-12-01'), -1, LIMITS)).toBeNull();
    expect(beside(year('2024-01-01'), 1, LIMITS)?.from).toBe('2025-01-01');
    expect(beside(year('2025-01-01'), 1, LIMITS)).toBeNull();
  });
});

it('can change for eight days after its end', () => {
  const until = (today: string) => changesUntil(month('2026-11-01'), today);
  expect(['2026-12-01', '2026-12-08', '2026-12-09'].map(until)).toEqual([
    ...['2026-12-08', '2026-12-08', null],
  ]);
});

it('is new in the first week of a month, in January also that of the year', () => {
  const on = (today: string) =>
    newReports(today).map((period) => reportAddress(1, period).slice(24));
  expect(on('2026-12-01')).toEqual(['2026-11']);
  expect(on('2026-12-07')).toEqual(['2026-11']);
  expect(on('2026-12-08')).toEqual([]);
  expect(on('2027-01-01')).toEqual(['2026-12', '2026']);
  expect(on('2027-01-08')).toEqual([]);
});
