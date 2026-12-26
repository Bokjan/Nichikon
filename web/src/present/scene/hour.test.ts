import { afterEach, describe, expect, it, vi } from 'vitest';
import { daylight, hourAt } from './hour';

const JAPAN = 'Asia/Tokyo';
const at = (time: string, timeZone = JAPAN) => hourAt(Date.parse(`${time}+09:00`), timeZone);
const MINUTE = 60_000;

afterEach(() => vi.unstubAllEnvs());

describe('sunrise and sunset', () => {
  // Those of the almanac for Nagoya, which is in the middle of Japan.
  it.each([
    ['spring', 79, 5.92, 18.05],
    ['summer', 172, 4.63, 19.17],
    ['autumn', 266, 5.62, 17.75],
    ['winter', 356, 6.95, 16.73],
  ])('are right to ten minutes in %s', (_, day, rise, set) => {
    expect(Math.abs(daylight(day).rise - rise)).toBeLessThan(1 / 6);
    expect(Math.abs(daylight(day).set - set)).toBeLessThan(1 / 6);
  });
});

describe('the hour of the sky', () => {
  it('has the sun in the middle of its way at noon, and the moon at midnight', () => {
    for (const day of ['2026-06-21', '2026-12-22']) {
      const noon = at(`${day}T12:00:00`);
      expect(noon).toMatchObject({ from: 'day', to: 'day', isDay: true, stars: 0 });
      expect(Math.abs(noon.sun - 0.5)).toBeLessThan(0.05);
      const midnight = at(`${day}T00:00:00`);
      expect(midnight).toMatchObject({ from: 'night', to: 'night', isDay: false, stars: 1 });
      expect(Math.abs(midnight.moon - 0.5)).toBeLessThan(0.05);
    }
  });

  it('follows the season', () => {
    expect(at('2026-06-21T18:30:00').isDay).toBe(true);
    expect(at('2026-12-22T18:30:00')).toMatchObject({ isDay: false, from: 'night' });
    expect(at('2026-06-21T05:00:00').isDay).toBe(true);
    expect(at('2026-12-22T05:00:00').isDay).toBe(false);
  });

  it('goes by the clock of the home, not by that of the browser', () => {
    const noon = at('2026-12-22T12:00:00');
    vi.stubEnv('TZ', 'America/New_York');
    expect(new Date('2026-12-22T12:00:00+09:00').getHours()).toBe(22);
    expect(at('2026-12-22T12:00:00')).toEqual(noon);
    // Elsewhere it is another hour at the same time, and another day of the year.
    expect(at('2026-12-22T12:00:00', 'America/New_York').isDay).toBe(false);
  });

  it('takes the time of Japan if the browser does not know the time zone', () => {
    expect(at('2026-12-22T12:00:00', 'Unknown/Zone')).toEqual(at('2026-12-22T12:00:00'));
  });

  it('changes without a jump, from minute to minute of a day', () => {
    for (const day of ['2026-06-21', '2026-12-22']) {
      let last = at(`${day}T00:00:00`);
      const phases = [last.from];
      for (let minute = 1; minute <= 24 * 60; minute++) {
        const now = hourAt(Date.parse(`${day}T00:00:00+09:00`) + minute * MINUTE, JAPAN);
        for (const part of [now.part, now.sun, now.moon, now.stars]) {
          expect(part).toBeGreaterThanOrEqual(0);
          expect(part).toBeLessThanOrEqual(1);
        }
        expect(Math.abs(now.stars - last.stars)).toBeLessThan(0.02);
        // One that is up moves slowly, and only one that is not goes to where it comes up.
        const kind = now.isDay ? 'sun' : 'moon';
        expect(Math.abs(now[kind] - last[kind])).toBeLessThan(0.01);
        if (now.from === last.from && now.to === last.to) {
          expect(Math.abs(now.part - last.part)).toBeLessThan(0.02);
        } else {
          // From the end of two phases to the beginning of the next two, in either direction.
          expect(now.from === last.to || now.to === last.from).toBe(true);
          expect(Math.min(now.part, 1 - now.part)).toBeLessThan(0.02);
        }
        if (now.from !== phases.at(-1)) phases.push(now.from);
        last = now;
      }
      expect(new Set(phases)).toEqual(
        new Set(['night', 'dawn', 'morning', 'day', 'evening', 'dusk']),
      );
    }
  });
});
