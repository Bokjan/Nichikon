import { expect, it } from 'vitest';
import {
  addDays,
  addMonths,
  dateIn,
  formatEnergy,
  formatMinute,
  formatMoment,
  formatPower,
  formatTime,
  isFlowing,
  startOf,
} from './format';

it('writes power in kW, whatever its size and direction', () => {
  expect([0, 4, 5, -1234, 1015, 12_345, null].map(formatPower)).toEqual([
    '0.00',
    '0.00',
    '0.01',
    '1.23',
    '1.02',
    '12.35',
    '－',
  ]);
});

it('takes for flowing exactly what is not shown as 0.00', () => {
  for (let watts = -20; watts <= 20; watts++) {
    expect(isFlowing(watts), String(watts)).toBe(formatPower(watts) !== '0.00');
  }
  expect(isFlowing(null)).toBe(false);
});

it('writes energy in kWh, and never less than nothing', () => {
  expect([0, 49, 50, 1250, 123_456, -3, -80, null].map(formatEnergy)).toEqual([
    '0.0',
    '0.0',
    '0.1',
    '1.3',
    '123.5',
    '0.0',
    '0.0',
    '－',
  ]);
});

it('shows the time at the home', () => {
  const time = '2026-12-24T03:04:05Z';
  expect(formatTime(time, 'Asia/Tokyo')).toBe('12:04:05');
  expect(formatTime(time, 'Europe/Berlin')).toBe('4:04:05');
  expect(formatTime(time, 'Mars/Olympus')).toBe('3:04:05 UTC');
  expect(formatMinute(time, 'Asia/Tokyo')).toBe('12:04');
});

it('adds the date to a moment that was not today', () => {
  const now = Date.parse('2026-12-23T15:00:01Z');
  expect(formatMoment('2026-12-23T15:00:00Z', 'Asia/Tokyo', now)).toBe('0:00');
  expect(formatMoment('2026-12-23T14:59:59Z', 'Asia/Tokyo', now)).toBe('12月23日 23:59');
  expect(formatMoment('2026-12-22T14:59:59Z', 'Mars/Olympus', now)).toBe('12月22日 14:59 UTC');
});

it('knows the date at the home', () => {
  expect(dateIn('2026-12-31T14:59:59Z', 'Asia/Tokyo')).toBe('2026-12-31');
  expect(dateIn('2026-12-31T15:00:00Z', 'Asia/Tokyo')).toBe('2027-01-01');
  expect(dateIn('2026-12-31T15:00:00Z', 'Mars/Olympus')).toBe('2026-12-31');
});

it('counts days by the calendar', () => {
  expect(addDays('2026-12-31', 1)).toBe('2027-01-01');
  expect(addDays('2028-03-01', -1)).toBe('2028-02-29');
});

it('goes from month to month, to the same day if there is one', () => {
  for (const [date, months, expected] of [
    ['2026-12-24', 1, '2027-01-24'],
    ['2026-01-31', 1, '2026-02-28'],
    ['2023-01-31', 13, '2024-02-29'],
    ['2026-01-01', -1, '2025-12-01'],
    ['2026-03-31', -4, '2025-11-30'],
    ['2026-05-31', 0, '2026-05-31'],
    ['2000-01-01', 1200, '2100-01-01'],
  ] as const) {
    expect(addMonths(date, months), date).toBe(expected);
  }
});

it('knows when a date begins at the home, also where the clocks are changed', () => {
  const start = (date: string, zone: string) => new Date(startOf(date, zone)).toISOString();
  expect(start('2026-12-24', 'Asia/Tokyo')).toBe('2026-12-23T15:00:00.000Z');
  expect(start('2026-03-29', 'Europe/Berlin')).toBe('2026-03-28T23:00:00.000Z');
  expect(start('2026-03-30', 'Europe/Berlin')).toBe('2026-03-29T22:00:00.000Z');
  expect(start('2026-10-26', 'Europe/Berlin')).toBe('2026-10-25T23:00:00.000Z');
  // The clocks are changed after midnight there, but before midnight in UTC.
  expect(start('2026-10-04', 'Australia/Sydney')).toBe('2026-10-03T14:00:00.000Z');
  expect(start('2026-03-09', 'America/New_York')).toBe('2026-03-09T04:00:00.000Z');
});
