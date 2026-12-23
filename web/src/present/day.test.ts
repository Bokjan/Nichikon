import { describe, expect, it } from 'vitest';
import type { EnergyItem, Power } from '../api/client';
import { energyOf, powerOf } from '../test/server';
import {
  describeCurves,
  firstMeasured,
  lastMeasured,
  notesOn,
  selfSufficiency,
  valuesAt,
} from './day';

const TODAY = '2026-12-24';
const TOKYO = 'Asia/Tokyo';

const notes = (energy: Partial<EnergyItem>, power: Partial<Power> | null = {}) =>
  notesOn(energyOf(TODAY, energy), power && powerOf(TODAY, power), TOKYO);
const describeDay = (power: Partial<Power>) => describeCurves(powerOf(TODAY, power), TOKYO);

/** Minutes without a value. */
const none = (minutes: number): null[] => new Array(minutes).fill(null);

describe('the self-sufficiency', () => {
  const percent = (house_wh: number | null, bought_wh: number | null) =>
    selfSufficiency({ house_wh, bought_wh });

  it('is the part of the consumption that was not bought', () => {
    expect(percent(10_000, 2_500)).toBe(75);
    expect(percent(10_000, 0)).toBe(100);
  });

  it('is 0 if more was bought than used', () => {
    expect(percent(5_000, 8_000)).toBe(0);
  });

  it('is unknown without consumption or without one of the values', () => {
    expect(percent(0, 0)).toBeNull();
    expect(percent(-3, 0)).toBeNull();
    expect(percent(null, 100)).toBeNull();
    expect(percent(100, null)).toBeNull();
  });
});

describe('the notes on the totals', () => {
  const known = { pv_wh: 100, house_wh: 100, bought_wh: 0, sold_wh: 0 };
  const complete = { pv_power_w: [0, 0, 0, 0, 0, 0] };

  it('are mostly not needed', () => {
    expect(notes(known, complete)).toEqual([]);
    // Without the curves, it is not known since when there are readings.
    expect(notes(known, null)).toEqual([]);
  });

  it('say from when the energy is if readings are missing at the start', () => {
    const from = (gap_from: string) => notes({ ...known, gap_from }, complete);
    expect(from('2026-12-23T14:10:00Z')).toEqual([
      '測定が途切れていたため、昨日 23:10 から今日の最初の測定までの分をすべて含みます。',
    ]);
    expect(from('2026-12-20T14:10:00Z')[0]).toContain('、12月20日 23:10 から');
    // Three minutes make no difference that could be seen.
    expect(from('2026-12-23T14:57:00Z')).toEqual([]);
    expect(from('2026-12-23T14:56:00Z')).toHaveLength(1);
  });

  it('say so if the first readings ever were made today', () => {
    const power = { pv_power_w: [...none(545), 100] };
    expect(notes(known, power)).toEqual([
      '今日は 9:05 に測定を始めたため、それより前の分は含みません。',
    ]);
    expect(notes(known, { pv_power_w: [...none(3), 100] })).toEqual([]);
  });

  it('say so if something may be missing', () => {
    const text = '正しく読み取れなかった値があるため、実際より少ないことがあります。';
    expect(notes({ ...known, resets: 1 }, complete)).toEqual([text]);
    expect(notes({ ...known, implausible: 1 }, complete)).toEqual([text]);
  });

  it('say nothing about totals that are not there', () => {
    expect(notes({ gap_from: '2026-12-22T14:10:00Z', resets: 1 }, complete)).toEqual([]);
  });
});

describe('the curves in words', () => {
  it('have the highest values and when they were', () => {
    const power = {
      pv_power_w: [null, 0, 3210, 3210, null],
      house_power_w: [null, 500, 400, 1234, null],
      soc_percent: [null, 40, 41, 39, null],
    };
    expect(describeDay(power)).toBe(
      '0:01 から 0:03 までの推移。発電は最大 3.21 kW（0:02）。消費は最大 1.23 kW（0:03）。' +
        '残量は 39 % から 41 % の間。',
    );
  });

  it('mention a gap, but not single readings that are missing', () => {
    const text = '測定が途切れた時間があります。';
    const withGap = (minutes: number) => describeDay({ pv_power_w: [1, ...none(minutes), 1] });
    expect(withGap(9)).not.toContain(text);
    expect(withGap(10)).toContain(text);
  });

  it('say so if there are none', () => {
    expect(describeDay({ pv_power_w: none(5) })).toBe('今日の測定値はまだありません。');
  });
});

it('finds the first and the last measurement of anything that is drawn', () => {
  const power = powerOf(TODAY, {
    pv_power_w: [null, null, 5, null, null],
    house_power_w: [null, 0, null, null, null],
    soc_percent: [null, null, null, 0, null],
  });
  expect([firstMeasured(power), lastMeasured(power)]).toEqual([1, 3]);
  expect(lastMeasured(powerOf(TODAY))).toBeNull();
});

it('has the values at a moment, and does not make up those that are missing', () => {
  const power = powerOf(TODAY, {
    pv_power_w: [0, 1500],
    house_power_w: [-30, null],
    soc_percent: [9, 8],
  });
  // Calculated, and so a little less than nothing.
  expect(valuesAt(power, 0, TOKYO).house).toBe('0.00 kW');
  expect(valuesAt(power, 1, TOKYO)).toEqual({
    time: '0:01',
    solar: '1.50 kW',
    house: '－',
    charge: '8 %',
  });
});
