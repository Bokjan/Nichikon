import { describe, expect, it } from 'vitest';
import {
  dayStarts,
  energyScale,
  INTERVALS_OF_HOUR,
  powerScale,
  signedEnergyScale,
  signedPowerScale,
  visibleTicks,
} from './axis';

describe('the hours of a day', () => {
  const ticks = (start: string, end: string, timeZone: string) =>
    visibleTicks(Date.parse(start), Date.parse(end), timeZone, {
      from: 0,
      to: (Date.parse(end) - Date.parse(start)) / 60_000,
    }).map(({ at, label }) => [at / 60, label]);

  it('are evenly spread', () => {
    expect(ticks('2026-12-23T15:00Z', '2026-12-24T15:00Z', 'Asia/Tokyo')).toEqual([
      [0, '0時'],
      [6, '6時'],
      [12, '12時'],
      [18, '18時'],
      [24, '24時'],
    ]);
  });

  it('are closer to each other where there is room for more', () => {
    const [start, end] = ['2026-12-23T15:00Z', '2026-12-24T15:00Z'].map(Date.parse) as [
      number,
      number,
    ];
    const ticks = visibleTicks(start, end, 'Asia/Tokyo', { from: 0, to: 1440 }, [], 8);
    expect(ticks.map(({ at }) => at / 60)).toEqual([0, 3, 6, 9, 12, 15, 18, 21, 24]);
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

describe('a visible part', () => {
  /** What is written between two times of a day or a week: its label at its minute. */
  const labels = (
    [start, end]: [string, string],
    timeZone: string,
    [from, to]: [number, number],
    days?: number[],
  ) =>
    visibleTicks(Date.parse(start), Date.parse(end), timeZone, { from, to }, days).map(
      ({ at, label }) => `${label}@${at}`,
    );
  const TOKYO: [string, string] = ['2026-12-23T15:00Z', '2026-12-24T15:00Z'];
  const WEEK: [string, string] = ['2026-12-20T15:00Z', '2026-12-27T15:00Z'];

  it('has times as far apart as there is room for', () => {
    const at = (from: number, to: number) => labels(TOKYO, 'Asia/Tokyo', [from, to]);
    expect(at(680, 700)).toEqual(['11:20@680', '11:25@685', '11:30@690', '11:35@695', '11:40@700']);
    expect(at(685, 740)).toEqual([
      ...['11:30@690', '11:40@700', '11:50@710', '12:00@720', '12:10@730', '12:20@740'],
    ]);
    expect(at(680, 785)).toEqual(['11:30@690', '12:00@720', '12:30@750', '13:00@780']);
    expect(at(700, 940)).toEqual(['12時@720', '13時@780', '14時@840', '15時@900']);
    expect(at(700, 1300)).toEqual(['12時@720', '14時@840', '16時@960', '18時@1080', '20時@1200']);
    expect(at(1380, 1440)).toHaveLength(7);
    expect(at(1380, 1440).at(-1)).toBe('24:00@1440');
    expect(at(1200, 1440).at(-1)).toBe('24時@1440');
  });

  it('has the hours of each day of a week, and only the days over most of it', () => {
    const days = [0, 1, 2, 3, 4, 5, 6, 7].map((day) => day * 1440);
    const at = (from: number, to: number) => labels(WEEK, 'Asia/Tokyo', [from, to], days);
    expect(at(1440 + 600, 2 * 1440 + 600)).toEqual([
      ...['12時@2160', '18時@2520', '0時@2880', '6時@3240'],
    ]);
    expect(at(1000, 1000 + 4 * 1440)).toEqual(['@1440', '@2880', '@4320', '@5760']);
    // Among the hours, a day begins somewhere.
    const [start, end] = WEEK.map(Date.parse) as [number, number];
    const ticks = visibleTicks(start, end, 'Asia/Tokyo', { from: 2040, to: 3480 }, days);
    expect(ticks.filter(({ isDay }) => isDay).map(({ at }) => at)).toEqual([2880]);
  });

  it('is right where the clocks change', () => {
    const autumn: [string, string] = ['2026-10-24T22:00Z', '2026-10-25T23:00Z'];
    const spring: [string, string] = ['2026-03-28T23:00Z', '2026-03-29T22:00Z'];
    // 2時 really comes twice, and does not come at all.
    expect(labels(autumn, 'Europe/Berlin', [50, 310])).toEqual([
      ...['1時@60', '2時@120', '2時@180', '3時@240', '4時@300'],
    ]);
    expect(labels(spring, 'Europe/Berlin', [50, 310])).toEqual([
      ...['1時@60', '3時@120', '4時@180', '5時@240', '6時@300'],
    ]);
    // Among steps of several hours, midnight is written once in Cuba, also if only the second is visible.
    const havana: [string, string] = ['2026-11-01T04:00Z', '2026-11-02T05:00Z'];
    expect(labels(havana, 'America/Havana', [30, 1000])[0]).toBe('3時@240');
  });

  it('is right in time zones that are not whole hours ahead', () => {
    const nepal: [string, string] = ['2026-12-23T18:15Z', '2026-12-24T18:15Z'];
    expect(labels(nepal, 'Asia/Kathmandu', [55, 95])).toEqual([
      ...['1:00@60', '1:10@70', '1:20@80', '1:30@90'],
    ]);
  });

  it('has no times if the time zone is unknown here', () => {
    expect(labels(TOKYO, 'Mars/Olympus', [600, 660])).toEqual(['@600', '@660']);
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

describe('the days of a week', () => {
  const lengths = (start: string, end: string, timeZone: string) => {
    const starts = dayStarts(Date.parse(start), Date.parse(end), timeZone, 7);
    return starts.slice(1).map((at, index) => (at - (starts[index] ?? 0)) / 60);
  };

  it('are as long as they are', () => {
    const usual = new Array(7).fill(24);
    expect(lengths('2026-12-20T15:00Z', '2026-12-27T15:00Z', 'Asia/Tokyo')).toEqual(usual);
    const autumn = [...usual.slice(1), 25];
    expect(lengths('2026-10-18T22:00Z', '2026-10-25T23:00Z', 'Europe/Berlin')).toEqual(autumn);
    // Midnight does not exist on that Sunday, and comes twice on this one.
    const chile = [24, 24, 24, 24, 24, 24, 23];
    expect(lengths('2026-08-31T04:00Z', '2026-09-07T03:00Z', 'America/Santiago')).toEqual(chile);
    expect(lengths('2026-10-26T04:00Z', '2026-11-02T05:00Z', 'America/Havana')).toEqual(autumn);
  });

  it('are equal if the time zone is unknown here', () => {
    const equal = new Array(7).fill(24);
    expect(lengths('2026-12-20T15:00Z', '2026-12-27T15:00Z', 'Mars/Olympus')).toEqual(equal);
  });
});

it('has something of both directions around 0', () => {
  const scale = (...watts: (number | null)[]) => {
    const { min, max, interval } = signedPowerScale(watts);
    return [min, max, interval];
  };
  expect(scale()).toEqual([-0.5, 0.5, 0.5]);
  expect(scale(null, 0, 2100)).toEqual([-1, 3, 1]);
  expect(scale(-2100, 100)).toEqual([-3, 1, 1]);
  expect(scale(-3000, 3000)).toEqual([-4, 4, 2]);
  expect(scale(-6000, 3000)).toEqual([-6, 4, 2]);
});

it('has fewer lines where a chart is low', () => {
  expect(signedPowerScale([-3200, 30], null, 5)).toEqual({ min: -4, max: 1, interval: 1 });
  expect(signedPowerScale([-3200, 30], null, 4)).toEqual({ min: -4, max: 2, interval: 2 });
});

it('ends at 0 if only one direction is wanted, and fits what is there', () => {
  const values = [-300, 4200, null];
  expect(signedPowerScale(values, 'down')).toEqual({ min: -0.5, max: 0, interval: 0.5 });
  expect(signedPowerScale(values, 'up')).toEqual({ min: 0, max: 5, interval: 1 });
  expect(signedEnergyScale([12_500], [400], 'down')).toEqual({ min: -1, max: 0, interval: 1 });
  expect(signedEnergyScale([12_500], [400], 'up')).toEqual({ min: 0, max: 15, interval: 5 });
});

it('has smaller steps for the energy of an hour', () => {
  expect(energyScale([[300]], INTERVALS_OF_HOUR)).toEqual({ max: 1, interval: 0.5 });
  expect(signedEnergyScale([300], [700], null, INTERVALS_OF_HOUR)).toEqual({
    ...{ min: -1, max: 0.5, interval: 0.5 },
  });
});

it('chooses round numbers for the energy, from a day up to all of the time', () => {
  const scale = (...values: (number | null)[]) => {
    const { max, interval } = energyScale([values, [null]]);
    return [max, interval];
  };
  expect(scale()).toEqual([1, 1]);
  expect(scale(null, 300)).toEqual([1, 1]);
  expect(scale(18_500)).toEqual([20, 5]);
  expect(scale(20_100)).toEqual([30, 10]);
  expect(scale(688_300)).toEqual([800, 200]);
  expect(scale(11_000_000)).toEqual([15_000, 5000]);
});

it('has something of both directions of energy, each with its own values', () => {
  const scale = (up: (number | null)[], down: (number | null)[]) => {
    const { min, max, interval } = signedEnergyScale(up, down);
    return [min, max, interval];
  };
  expect(scale([null], [])).toEqual([-1, 1, 1]);
  expect(scale([12_500], [400])).toEqual([-5, 15, 5]);
  expect(scale([0], [160_000])).toEqual([-200, 50, 50]);
});
