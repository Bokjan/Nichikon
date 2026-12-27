import { expect, it } from 'vitest';
import { weatherOf } from '../../test/server';
import { coverOf, isOvercast } from './cover';

it('is not known unless somebody has said so', () => {
  expect(coverOf(null)).toBeNull();
  expect(coverOf(weatherOf())).toBeNull();
  expect(coverOf(weatherOf({ source: 'forecast', precipitation: 'none' }))).toBeNull();
  expect(coverOf(weatherOf({ cloud_cover_percent: 0 }))).toEqual({ clouds: 0, falling: null });
});

it('has clouds for whatever falls', () => {
  for (const cloud_cover_percent of [null, 0, 30, 100]) {
    const cover = coverOf(weatherOf({ cloud_cover_percent, precipitation: 'rain' }));
    expect(isOvercast(cover?.clouds ?? 0)).toBe(true);
    expect(cover?.falling).toEqual({ what: 'rain', strength: 1 });
  }
  const snow = weatherOf({ precipitation: 'snow', intensity: 'heavy' });
  expect(coverOf(snow)?.falling).toEqual({ what: 'snow', strength: 3 });
});

it('takes the three guesses of the server for three different skies', () => {
  expect([10, 60, 95].map(isOvercast)).toEqual([false, false, true]);
});
