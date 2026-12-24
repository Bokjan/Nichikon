import { describe, expect, it } from 'vitest';
import { selfConsumption, selfSufficiency } from './shares';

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

describe('the self-consumption', () => {
  const percent = (pv_wh: number | null, sold_wh: number | null) =>
    selfConsumption({ pv_wh, sold_wh });

  it('is the part of the generation that was not sold', () => {
    expect(percent(10_000, 2_500)).toBe(75);
    expect(percent(10_000, 0)).toBe(100);
    expect(percent(10_000, 10_000)).toBe(0);
  });

  it('is unknown, and not 0, if more was sold than generated', () => {
    expect(percent(5_000, 5_001)).toBeNull();
  });

  it('is unknown without generation or without one of the values', () => {
    expect(percent(0, 0)).toBeNull();
    expect(percent(null, 100)).toBeNull();
    expect(percent(100, null)).toBeNull();
  });
});
