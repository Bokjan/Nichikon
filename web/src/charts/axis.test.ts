import { describe, expect, it } from 'vitest';
import { dayTicks, powerScale } from './axis';

describe('the hours of a day', () => {
  const ticks = (start: string, end: string, timeZone: string) =>
    dayTicks(Date.parse(start), Date.parse(end), timeZone, 6).map(({ at, label }) => [
      at / 60,
      label,
    ]);

  it('are evenly spread', () => {
    expect(ticks('2026-12-23T15:00Z', '2026-12-24T15:00Z', 'Asia/Tokyo')).toEqual([
      [0, '0時'],
      [6, '6時'],
      [12, '12時'],
      [18, '18時'],
      [24, '24時'],
    ]);
  });

  it('come earlier when the clocks go forward, on a day of 23 hours', () => {
    expect(ticks('2026-03-28T23:00Z', '2026-03-29T22:00Z', 'Europe/Berlin')).toEqual([
      [0, '0時'],
      [5, '6時'],
      [11, '12時'],
      [17, '18時'],
      [23, '24時'],
    ]);
  });

  it('come later when they go back, on a day of 25 hours', () => {
    expect(ticks('2026-10-24T22:00Z', '2026-10-25T23:00Z', 'Europe/Berlin')).toEqual([
      [0, '0時'],
      [7, '6時'],
      [13, '12時'],
      [19, '18時'],
      [25, '24時'],
    ]);
  });

  it('are written once, even if midnight comes twice', () => {
    // In Cuba, 1:00 becomes 0:00.
    const labels = ticks('2026-11-01T04:00Z', '2026-11-02T05:00Z', 'America/Havana');
    expect(labels.map(([, label]) => label)).toEqual(['0時', '6時', '12時', '18時', '24時']);
  });

  it('are left out if the time zone is unknown here', () => {
    expect(ticks('2026-12-23T15:00Z', '2026-12-24T15:00Z', 'Mars/Olympus')).toEqual([
      [0, ''],
      [24, ''],
    ]);
  });

  it('can be shifted by half an hour', () => {
    expect(ticks('2026-04-04T13:00Z', '2026-04-05T13:30Z', 'Australia/Lord_Howe')[1]).toEqual([
      6.5,
      '6時',
    ]);
  });
});

it('chooses round numbers for the power', () => {
  const scale = (...watts: (number | null)[]) => powerScale([watts, [null]]);
  expect(scale()).toEqual({ interval: 0.5, max: 1 });
  expect(scale(0, null, 900)).toEqual({ interval: 0.5, max: 1 });
  expect(scale(2100)).toEqual({ interval: 1, max: 3 });
  expect(scale(4000)).toEqual({ interval: 1, max: 4 });
  expect(scale(5200)).toEqual({ interval: 2, max: 6 });
  expect(scale(12_340)).toEqual({ interval: 5, max: 15 });
});
