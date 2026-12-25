import { expect, it } from 'vitest';
import type { Reading } from '../api/client';
import {
  batteryStream,
  batteryText,
  estimateText,
  fillOf,
  gridStream,
  modeText,
  periodText,
  solarStream,
  storedEnergy,
  thickness,
} from './streams';

it('says with the name and the arrow where the power flows', () => {
  expect(solarStream(1000)).toEqual({ label: '太陽光', place: 'solar', direction: 'to_house' });
  expect(gridStream(-1000)).toEqual({ label: '買電', place: 'grid', direction: 'to_house' });
  expect(gridStream(1000)).toEqual({ label: '売電', place: 'sold', direction: 'from_house' });
  expect(batteryStream(-1000)).toEqual({
    label: '放電',
    place: 'discharged',
    direction: 'to_house',
  });
  expect(batteryStream(1000)).toEqual({ label: '充電', place: 'battery', direction: 'from_house' });
});

it('has no direction for what is shown as 0.00 kW, or not known', () => {
  for (const watts of [0, 4, -4, null]) {
    expect(solarStream(watts)).toEqual({ label: '太陽光', place: 'solar', direction: 'none' });
    expect(gridStream(watts)).toEqual({ label: '系統', place: 'grid', direction: 'none' });
    expect(batteryStream(watts)).toEqual({ label: '蓄電池', place: 'battery', direction: 'none' });
  }
  expect(gridStream(-5).direction).toBe('to_house');
  expect(gridStream(5).direction).toBe('from_house');
});

it('draws lines from 2 px to 10 px at 6 kW, whatever the direction', () => {
  expect([null, 0, 3000, -3000, 6000, 12_000, -12_000].map(thickness)).toEqual([
    2, 2, 6, 6, 10, 10, 10,
  ]);
});

it('names the modes, also those of a newer server', () => {
  expect(modeText('green')).toBe('グリーンモード');
  expect(modeText('selling')).toBe('売電モード');
  expect(modeText('manual_charging')).toBe('蓄電池充電');
  expect(modeText('other')).toBe('その他のモード');
  expect(modeText('storm' as 'other')).toBe('その他のモード');
  expect(modeText(null)).toBeNull();
});

it('writes times as the app of the vendor does', () => {
  expect(periodText('01:00', '00:05')).toBe('1:00～0:05');
  expect(periodText('10:02', '23:59')).toBe('10:02～23:59');
});

type State = Reading['operating_state'];
const at = (battery_power_w: number | null, operating_state: State = 'automatic') => ({
  battery_power_w,
  operating_state,
});

it('goes by the power for what the battery is doing, as its name does', () => {
  const states = ['automatic', 'other', 'standby', 'charging', 'discharging', null] as const;
  for (const state of states) {
    expect(batteryText(at(500, state))).toBe('充電中');
    expect(batteryText(at(-500, state))).toBe('放電中');
    expect(batteryText(at(4, state))).toBe('待機中');
  }
});

it('goes by the state of the device for what the power cannot say', () => {
  for (const watts of [500, 0, null]) {
    expect(batteryText(at(watts, 'test'))).toBe('試運転中');
    expect(batteryText(at(watts, 'restart'))).toBe('再起動中');
    expect(batteryText(at(watts, 'capacity_recalculation'))).toBe('容量の測定中');
  }
  expect(batteryText(at(null, 'charging'))).toBe('充電中');
  expect(batteryText(at(null, 'rapid_charging'))).toBe('充電中');
  expect(batteryText(at(null, 'discharging'))).toBe('放電中');
  expect(batteryText(at(null, 'standby'))).toBe('待機中');
  for (const state of ['automatic', 'other', null] as const) {
    expect(batteryText(at(null, state))).toBeNull();
  }
});

it('words the estimate', () => {
  const full = (minutes: number) => estimateText({ kind: 'full', minutes }, at(1000));
  expect(full(120)).toBe('約 2 時間で満充電');
  expect(full(90)).toBe('約 1 時間半で満充電');
  expect(full(75)).toBe('約 1 時間 15 分で満充電');
  expect(estimateText({ kind: 'empty', minutes: 45 }, at(-1000))).toBe('約 45 分で空');
  expect(estimateText({ kind: 'empty', minutes: 1440 }, at(-1000))).toBe('約 24 時間で空');
  expect(estimateText(null, at(1000))).toBeNull();
});

it('has no estimate that contradicts what happens just now', () => {
  const empty = { kind: 'empty', minutes: 45 } as const;
  const full = { kind: 'full', minutes: 45 } as const;
  for (const watts of [1000, 0, null]) expect(estimateText(empty, at(watts))).toBeNull();
  for (const watts of [-1000, 0, null]) expect(estimateText(full, at(watts))).toBeNull();
  // The power is not known, or has another reason.
  expect(estimateText(full, at(null, 'charging'))).toBeNull();
  expect(estimateText(full, at(1000, 'test'))).toBeNull();
});

it('fills the battery as far as it is charged', () => {
  expect([0, 34, 100, 120, null].map(fillOf)).toEqual([0, 0.34, 1, 1, 0]);
});

it('gives the energy in the battery only together with what fits into it', () => {
  const stored = (dischargeable_wh: number | null, discharge_capacity_wh: number | null) =>
    storedEnergy({ dischargeable_wh, discharge_capacity_wh });
  expect(stored(7749, 13_034)).toEqual({ left: '7.7', full: '13.0' });
  expect(stored(0, 13_034)).toEqual({ left: '0.0', full: '13.0' });
  expect(stored(null, 13_034)).toBeNull();
  expect(stored(7749, null)).toBeNull();
  expect(stored(0, 0)).toBeNull();
  // Never more than that, whatever the device says.
  expect(stored(13_200, 13_034)).toEqual({ left: '13.0', full: '13.0' });
});
