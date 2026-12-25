import { expect, it } from 'vitest';
import { reading } from '../test/eventSource';
import { powerOf } from '../test/server';
import { type Highest, higher } from './highest';

const NOTHING: Highest = { day: null, solar: null, house: null };
const at = (ts: string, pv_power_w: number | null, house_power_w: number | null) =>
  reading({ ts, pv_power_w, house_power_w });
const NOON = '2026-12-24T03:00:00Z';
const POWER = powerOf('2026-12-24', {
  pv_power_max_w: [0, 1900, null, 1200],
  house_power_max_w: [300, 200, null, 400],
});

it('is that of the curves, or a higher one of this moment', () => {
  expect(higher(NOTHING, POWER, null)).toMatchObject({ solar: 1900, house: 400 });
  expect(higher(NOTHING, POWER, at(NOON, 1800, 2000))).toMatchObject({ solar: 1900, house: 2000 });
});

it('does not fall when the reading does, before the curves have that minute', () => {
  const before = higher(NOTHING, POWER, at(NOON, 2500, 100));
  expect(higher(before, POWER, at(NOON, 1000, 100))).toBe(before);
  expect(before.solar).toBe(2500);
});

it('begins anew with each day, and does not take a reading of another one', () => {
  const before = higher(NOTHING, POWER, at(NOON, 2500, 3000));
  const next = powerOf('2026-12-25');
  expect(higher(before, next, at('2026-12-24T14:59:59Z', 5000, 5000))).toEqual({
    ...{ day: next.start, solar: null, house: null },
  });
  expect(higher(before, next, at('2026-12-24T15:00:01Z', 0, 250))).toMatchObject({
    ...{ solar: 0, house: 250 },
  });
});

it('is not known without values, and not 0', () => {
  expect(higher(NOTHING, powerOf('2026-12-24'), at(NOON, null, null))).toMatchObject({
    ...{ solar: null, house: null },
  });
  expect(higher(NOTHING, null, at(NOON, 100, 100))).toBe(NOTHING);
});
