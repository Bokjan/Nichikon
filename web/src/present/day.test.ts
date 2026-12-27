import { describe, expect, it } from 'vitest';
import type { EnergyItem, Power } from '../api/client';
import { energyOf, powerOf } from '../test/server';
import { describeCurves, notesOn } from './day';

const TODAY = '2026-12-24';
const TOKYO = 'Asia/Tokyo';

const notes = (energy: Partial<EnergyItem>, power: Partial<Power> | null = {}) =>
  notesOn(energyOf(TODAY, energy), power && powerOf(TODAY, power), TOKYO);
const describeDay = (power: Partial<Power>) => describeCurves(powerOf(TODAY, power), TOKYO);

/** Minutes without a value. */
const none = (minutes: number): null[] => new Array(minutes).fill(null);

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
      '測定が途切れていたため、昨日 23:10から今日の最初の測定までの分もすべて含まれています。',
    ]);
    expect(from('2026-12-20T14:10:00Z')[0]).toContain('、12月20日 23:10から');
    // Three minutes make no difference that could be seen.
    expect(from('2026-12-23T14:57:00Z')).toEqual([]);
    expect(from('2026-12-23T14:56:00Z')).toHaveLength(1);
  });

  it('say so if the first readings ever were made today', () => {
    const power = { pv_power_w: [...none(545), 100] };
    expect(notes(known, power)).toEqual([
      '今日は9:05に測定を始めたため、それより前の分は含まれていません。',
    ]);
    expect(notes(known, { pv_power_w: [...none(3), 100] })).toEqual([]);
  });

  it('say so if something may be missing', () => {
    expect(notes({ ...known, resets: 1 }, complete)).toEqual([
      '機器の積算値が途中でリセットされたため、実際より少ない場合があります。',
    ]);
    expect(notes({ ...known, implausible: 1 }, complete)).toEqual([
      '正しく読み取れなかった値があるため、実際より少ない場合があります。',
    ]);
    expect(notes({ ...known, device_replaced: true }, complete)).toEqual([
      '機器を交換したため、前の機器の最後の測定から新しい機器の最初の測定までの分は含まれていません。',
    ]);
  });

  it('are there as soon as any amount is, also if that is only of the battery', () => {
    const gap_from = '2026-12-23T14:10:00Z';
    expect(notes({ charged_wh: 100, gap_from }, complete)).toHaveLength(1);
    expect(notes({ discharged_wh: 0, resets: 1 }, complete)).toHaveLength(1);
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
      '0:01から0:03までの推移。発電は最大3.21 kW（0:02）。消費は最大1.23 kW（0:03）。' +
        '残量は39%から41%の間。',
    );
  });

  it('have the highest value within a minute, and not the highest average', () => {
    const power = {
      pv_power_w: [2000, 2100],
      pv_power_max_w: [2900, 2200],
      house_power_w: [900, 1100, 1000],
      house_power_max_w: [900, 1500, 2600],
    };
    expect(describeDay(power)).toContain('発電は最大2.90 kW（0:00）。消費は最大2.60 kW（0:02）。');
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
