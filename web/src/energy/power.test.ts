import { describe, expect, it } from 'vitest';
import { powerOf } from '../test/server';
import { rowsAt } from './curves';
import { firstMeasured, lastMeasured, stepText } from './power';

const TODAY = '2026-12-24';
const TOKYO = 'Asia/Tokyo';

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
    grid_power_w: [-1200, 4],
    battery_power_w: [800, null],
    soc_percent: [9, 8],
  });
  const textAt = (index: number, hasExchange?: boolean) =>
    rowsAt(power, index, hasExchange).map(({ name, value }) => `${name} ${value}`);
  // What the house uses is calculated, and so a little less than nothing.
  expect(textAt(0)).toEqual(['発電 0.00 kW', '消費 0.00 kW', '残量 9 %']);
  expect(textAt(1)).toEqual(['発電 1.50 kW', '消費 －', '残量 8 %']);
  // The name says the direction, and there is none if nothing flows.
  expect(textAt(0, true).slice(2, 4)).toEqual(['買電 1.20 kW', '充電 0.80 kW']);
  expect(textAt(1, true).slice(2, 4)).toEqual(['系統 0.00 kW', '蓄電池 －']);
});

describe('the highest power within a minute', () => {
  const rowsOf = (average: number, most: number | null, step_s = 60) => {
    const change = { house_power_w: [average], house_power_max_w: [most], step_s };
    const [, house] = rowsAt(powerOf(TODAY, change), 0);
    return [house?.value, house?.most];
  };

  it('is given beside the average if it is clearly higher', () => {
    // A kettle for 40 seconds.
    expect(rowsOf(1100, 1500)).toEqual(['1.10 kW', '最大 1.50 kW']);
    expect(rowsOf(300, 500)[1]).toBe('最大 0.50 kW');
    expect(rowsOf(300, 499)[1]).toBeUndefined();
    // With much power, more goes up and down by itself.
    expect(rowsOf(4000, 4399)[1]).toBeUndefined();
    expect(rowsOf(4000, 4400)[1]).toBe('最大 4.40 kW');
    // Less than nothing is shown as nothing.
    expect(rowsOf(-10, 195)).toEqual(['0.00 kW', undefined]);
  });

  it('is not given for longer averages, or if it is not known', () => {
    expect(rowsOf(1100, 1500, 900)[1]).toBeUndefined();
    expect(rowsOf(1100, null)[1]).toBeUndefined();
    const power = powerOf(TODAY, { house_power_w: [null], house_power_max_w: [1500] });
    expect(rowsAt(power, 0)[1]).toMatchObject({ value: '－', most: undefined });
  });

  it('is given for what is generated and used only', () => {
    const power = powerOf(TODAY, {
      pv_power_w: [1000],
      pv_power_max_w: [3000],
      house_power_w: [1000],
      house_power_max_w: [2000],
      grid_power_w: [0],
      battery_power_w: [0],
    });
    const most = rowsAt(power, 0, true).map((row) => row.most);
    expect(most).toEqual(['最大 3.00 kW', '最大 2.00 kW', undefined, undefined, undefined]);
  });
});

it('says of an average from when to when it is, and the day if there are several', () => {
  const quarters = powerOf(TODAY, { step_s: 900 });
  expect(stepText(powerOf(TODAY), 65, TOKYO)).toBe('1:05');
  expect(stepText(quarters, 5, TOKYO)).toBe('1:15～1:30');
  expect(stepText(quarters, 5, TOKYO, true)).toBe('12月24日（木） 1:15～1:30');
});
