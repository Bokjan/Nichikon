import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../../api/client';
import { energyOf, summaryOf } from '../../test/server';
import { capacityCourseOf, emptyTime, fullCharges, healthCourseOf, longText } from './capacity';
import { destinationOf, sourceOf } from './split';

describe('the parts of an amount', () => {
  const energy = (change: Partial<EnergyItem>) => energyOf('2026-06-01', change);

  it('add up as they are shown, with shares of 100 % together', () => {
    const { total, parts, problem } = destinationOf(
      energy({ pv_wh: 10_050, sold_wh: 3_349, charged_wh: 0 }),
    );
    expect([total, parts?.own.amount, parts?.grid.amount]).toEqual(['10.1', '6.8', '3.3']);
    expect([parts?.own.share, parts?.grid.share]).toEqual(['67%', '33%']);
    expect(problem).toBeNull();
    const source = sourceOf(energy({ house_wh: 1000, bought_wh: 335 }));
    expect([source.parts?.own.share, source.parts?.grid.share]).toEqual(['67%', '33%']);
  });

  it('do not make a little look like nothing', () => {
    const shares = (sold_wh: number, pv_wh = 1_000_000) => {
      const { parts } = destinationOf(energy({ pv_wh, sold_wh }));
      return [parts?.own.share, parts?.grid.share, parts?.grid.amount];
    };
    expect(shares(6600)).toEqual(['99%以上', '1%未満', '6.6']);
    expect(shares(10_000)).toEqual(['99%', '1%', '10.0']);
    expect(shares(994_000)).toEqual(['1%未満', '99%以上', '994.0']);
    // Both would be rounded up.
    expect(shares(505_000)).toEqual(['50%', '50%', '505.0']);
    expect(shares(0)).toEqual(['100%', '0%', '0.0']);
    // What is shown as 0.0 has no share.
    expect(shares(40)).toEqual(['100%', '0%', '0.0']);
    expect(shares(1000, 1000)).toEqual(['0%', '100%', '1.0']);
    expect(shares(960, 1000)).toEqual(['0%', '100%', '1.0']);
  });

  it('are there if just as much was bought as used', () => {
    expect(sourceOf(energy({ house_wh: 1000, bought_wh: 1000 })).problem).toBeNull();
  });

  it('are not there without the amounts, or if there was nothing', () => {
    expect(destinationOf(energy({ pv_wh: 100 }))).toMatchObject({
      parts: null,
      problem: 'unknown',
    });
    expect(destinationOf(energy({ sold_wh: 100 }))).toMatchObject({
      total: '－',
      problem: 'unknown',
    });
    expect(destinationOf(energy({ pv_wh: 40, sold_wh: 0 }))).toMatchObject({
      ...{ parts: null, problem: 'nothing' },
    });
  });

  it('are not there if more was sold than generated, since it came from somewhere else', () => {
    expect(destinationOf(energy({ pv_wh: 1000, sold_wh: 1100 }))).toMatchObject({
      ...{ total: '1.0', parts: null, problem: 'more_sold' },
    });
  });

  it('are all of the grid if more was bought than used', () => {
    const { parts, problem } = sourceOf(energy({ house_wh: 1000, bought_wh: 1500 }));
    expect(parts).toEqual({
      own: { amount: '0.0', percent: 0, share: '0%' },
      grid: { amount: '1.5', percent: 100, share: '100%' },
    });
    expect(problem).toBe('more_bought');
  });
});

describe('the parts of the generated energy that stayed at home', () => {
  const kept = (pv_wh: number, sold_wh: number, charged_wh: number | null) =>
    destinationOf(energyOf('2026-06-01', { pv_wh, sold_wh, charged_wh }));
  const shown = (...amounts: [number, number, number]) => {
    const { kept: both, parts, problem } = kept(...amounts);
    expect(problem).toBeNull();
    return [both?.direct, both?.charged, parts?.grid].map((part) => [part?.amount, part?.share]);
  };

  it('are what was charged, and what is left of it', () => {
    expect(shown(10_000, 2_000, 5_000)).toEqual([
      ['3.0', '30%'],
      ['5.0', '50%'],
      ['2.0', '20%'],
    ]);
    // Both together are what is called 自家消費.
    expect(kept(10_000, 2_000, 5_000).parts?.own).toMatchObject({ amount: '8.0', share: '80%' });
  });

  it('add up as they are shown, however they are rounded', () => {
    for (const amounts of [
      [10_050, 3_349, 3_351],
      [1_000, 335, 335],
      [9_990, 3_330, 3_330],
      [12_345, 1_555, 6_666],
    ] as [number, number, number][]) {
      const { total, parts, kept: both } = kept(...amounts);
      const all = [both?.direct, both?.charged, parts?.grid];
      const sum = (values: (string | undefined)[]) =>
        values.reduce((sum, value) => sum + Number.parseFloat(value ?? ''), 0);
      expect(sum(all.map((part) => part?.amount))).toBeCloseTo(Number(total));
      expect(sum(all.map((part) => part?.share))).toBe(100);
    }
  });

  it('do not make a little look like nothing, or nothing like a little', () => {
    expect(shown(100_000, 0, 500)).toEqual([
      ['99.5', '99%以上'],
      ['0.5', '1%未満'],
      ['0.0', '0%'],
    ]);
    expect(shown(100_000, 0, 99_500)).toEqual([
      ['0.5', '1%未満'],
      ['99.5', '99%以上'],
      ['0.0', '0%'],
    ]);
    expect(shown(10_000, 4_000, 0)).toEqual([
      ['6.0', '60%'],
      ['0.0', '0%'],
      ['4.0', '40%'],
    ]);
    // Exactly all of it.
    expect(shown(10_000, 4_000, 6_000)).toEqual([
      ['0.0', '0%'],
      ['6.0', '60%'],
      ['4.0', '40%'],
    ]);
  });

  it('cannot be told apart if more was charged than stayed there, and the rest is still right', () => {
    const { kept: both, parts, problem } = kept(10_000, 4_000, 6_001);
    expect([both, problem]).toEqual([null, 'more_charged']);
    expect(parts?.own).toMatchObject({ amount: '6.0', share: '60%' });
    expect(parts?.grid).toMatchObject({ amount: '4.0', share: '40%' });
  });

  it('are not known without what was charged', () => {
    const { kept: both, parts, problem } = kept(10_000, 4_000, null);
    expect([both, problem]).toEqual([null, 'charge_unknown']);
    expect(parts?.own.share).toBe('60%');
  });

  it('are not there where the whole has no parts', () => {
    expect(kept(1000, 1100, 0)).toMatchObject({ kept: null, parts: null, problem: 'more_sold' });
    expect(kept(0, 0, 0)).toMatchObject({ kept: null, parts: null, problem: 'nothing' });
  });
});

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
