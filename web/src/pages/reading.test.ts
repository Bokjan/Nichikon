import { expect, it } from 'vitest';
import { reading } from '../test/eventSource';
import { describeReading, formatPower, formatTime } from './reading';

it('writes power in kW, whatever its size and direction', () => {
  expect([0, 4, 5, -1234, 12_345, null].map(formatPower)).toEqual([
    '0.00 kW',
    '0.00 kW',
    '0.01 kW',
    '1.23 kW',
    '12.35 kW',
    '－',
  ]);
});

it('says the direction with the name', () => {
  const names = (watts: number | null) => {
    const rows = describeReading(reading({ grid_power_w: watts, battery_power_w: watts }));
    return rows.slice(2, 4).map((row) => row.name);
  };
  expect(names(-1000)).toEqual(['買電', '放電']);
  expect(names(1000)).toEqual(['売電', '充電']);
  for (const none of [0, 4, -4, null]) expect(names(none)).toEqual(['系統', '蓄電池']);
});

it('shows the time at the home', () => {
  expect(formatTime('2026-12-24T03:04:05Z', 'Asia/Tokyo')).toBe('12:04:05');
  expect(formatTime('2026-12-24T03:04:05Z', 'Europe/Berlin')).toBe('4:04:05');
  expect(formatTime('2026-12-24T03:04:05Z', 'Mars/Olympus')).toBe('3:04:05 UTC');
});
