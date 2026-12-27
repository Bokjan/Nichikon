import { describe, expect, it } from 'vitest';
import { energyOf, summaryOf } from '../../test/server';
import { capacityCourseOf, emptyTime, fullCharges, healthCourseOf, longText } from './capacity';

describe('the time for which the battery was empty', () => {
  const summary = (samples: number, empty_minutes: number, soc_min: number | null = 0) =>
    summaryOf(energyOf('2026-06-01', { samples }), { empty_minutes, soc_min });

  it('is a part of the time that was measured', () => {
    expect(emptyTime(summary(1000, 200))).toEqual({ time: '3時間20分', share: '20%' });
    expect(emptyTime(summary(1000, 0))).toEqual({ time: '0分', share: '0%' });
    expect(emptyTime(summary(1000, 999))?.share).toBe('99%以上');
    expect(emptyTime(summary(1000, 1000))?.share).toBe('100%');
    expect(emptyTime(summary(1000, 1))?.share).toBe('1%未満');
  });

  it('is not known without readings, or without the charge', () => {
    expect(emptyTime(summary(0, 0))).toBeNull();
    expect(emptyTime(summary(1000, 0, null))).toBeNull();
  });

  it('has no minutes if it is long', () => {
    expect(longText(599)).toBe('9時間59分');
    expect(longText(14_790)).toBe('247時間');
  });
});

describe('how often a full battery was discharged', () => {
  const times = (discharged_wh: number | null, discharge_capacity_wh: number | null) =>
    fullCharges({ discharged_wh, discharge_capacity_wh });

  it('is a whole number, which can be none', () => {
    expect([times(180_700, 9500), times(4000, 9500), times(0, 9500)]).toEqual([19, 0, 0]);
  });

  it('is not known without the amount or the capacity', () => {
    expect([times(null, 9500), times(180_700, null), times(180_700, 0)]).toEqual([
      ...[null, null, null],
    ]);
  });
});

describe('the course of the capacity', () => {
  const items = (...values: (number | null)[]) =>
    values.map((discharge_capacity_wh) => energyOf('2026-06-01', { discharge_capacity_wh }));

  it('goes from the first to the last time at which it is known', () => {
    expect(capacityCourseOf(items(null, 9800, 9700, null, 9600, null))).toMatchObject({
      ...{ first: 1, last: 4, hasOther: false },
    });
  });

  it('is there from three values on', () => {
    expect(capacityCourseOf(items(9800, null, 9700))).toBeNull();
    expect(capacityCourseOf([])).toBeNull();
  });

  it('knows of another device within it', () => {
    const all = items(9800, 9700, 13_000);
    const replaced = (index: number) =>
      capacityCourseOf(all.map((item, at) => ({ ...item, device_replaced: at === index })))
        ?.hasOther;
    expect(replaced(2)).toBe(true);
    expect(
      capacityCourseOf(
        [...items(null), ...all].map((item, at) => ({ ...item, device_replaced: at === 0 })),
      )?.hasOther,
    ).toBe(false);
  });
});

describe('the course of the state of health', () => {
  const course = (...values: (number | null)[]) =>
    healthCourseOf(values.map((health_last) => energyOf('2026-06-01', { health_last })));

  it('is there only if it has changed', () => {
    expect(course(100, 100, null, 100)).toBeNull();
    expect(course(null, null, null)).toBeNull();
    expect(course(null, 100, null, 99, 99)).toMatchObject({ first: 1, last: 4 });
    // Also if it is the same again in the end.
    expect(course(100, 99, 100)).toMatchObject({ first: 0, last: 2 });
  });

  it('needs as many values as that of the capacity', () => {
    expect(course(100, 99)).toBeNull();
  });
});
