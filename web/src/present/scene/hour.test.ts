import { afterEach, describe, expect, it, vi } from 'vitest';
import { daylight, hourAt } from './hour';
import { moonUpAt } from './moon';
import { MIDDLE_OF_JAPAN } from './observer';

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
  it('has the sun in the middle of its way at noon, and stars at midnight', () => {
    for (const day of ['2026-06-21', '2026-12-22']) {
      const noon = at(`${day}T12:00:00`);
      expect(noon).toMatchObject({ from: 'day', to: 'day', isDay: true, stars: 0 });
      expect(Math.abs(noon.sun - 0.5)).toBeLessThan(0.05);
      const midnight = at(`${day}T00:00:00`);
      expect(midnight).toMatchObject({ from: 'night', to: 'night', isDay: false, stars: 1 });
    }
  });

  it('has the moon where it is and as it is, after sunset', () => {
    // Full in the morning of the 24th, so it is high in the middle of the nights before and after.
    for (const time of ['2026-12-24T00:00:00', '2026-12-25T00:00:00']) {
      const { moon } = at(time);
      expect(moon?.clear).toBe(1);
      expect(moon?.lit).toBeGreaterThan(0.98);
      expect(Math.abs((moon?.way ?? 0) - 0.5)).toBeLessThan(0.06);
    }
    // After the first quarter it is high in the evening, and about to go down at midnight.
    const [evening, late] = [at('2026-12-17T18:00:00').moon, at('2026-12-17T23:00:00').moon];
    expect(evening).toMatchObject({ isWaxing: true, clear: 1 });
    expect(Math.abs((evening?.way ?? 0) - 0.5)).toBeLessThan(0.06);
    expect(late?.way).toBeGreaterThan(0.9);
    // Around the last quarter it comes at midnight.
    expect(at('2026-12-03T02:00:00').moon).toMatchObject({ isWaxing: false, clear: 1 });
  });

  it('has no moon that is not up, too thin, or up by day', () => {
    expect(at('2026-12-18T01:00:00').moon).toBeNull();
    expect(at('2026-12-02T22:00:00').moon).toBeNull();
    // It was new on the 9th. On the 10th it is up until 17:18, after sunset, but less than a fiftieth of it is lit.
    const evening = Date.parse('2026-12-10T17:00:00+09:00');
    expect(moonUpAt(evening, MIDDLE_OF_JAPAN)?.set).toBeGreaterThan(evening + 10 * MINUTE);
    expect(hourAt(evening, JAPAN)).toMatchObject({ isDay: false, moon: null });
    expect(at('2026-12-11T17:20:00').moon?.lit).toBeLessThan(0.06);
    // High in the sky, in the morning after the last quarter.
    expect(at('2026-12-02T08:00:00').moon).toBeNull();
  });

  it('is that of another place if one is given', () => {
    const time = Date.parse('2026-12-10T16:20:00+09:00');
    const [east, west] = [
      { latitude: 43.3, longitude: 145.6 },
      { latitude: 31.6, longitude: 130.6 },
    ].map((observer) => hourAt(time, JAPAN, observer));
    expect([east?.isDay, west?.isDay]).toEqual([false, true]);
    const [sooner, later] = [
      { latitude: 35.5, longitude: 145 },
      { latitude: 35.5, longitude: 130 },
    ].map((observer) => hourAt(Date.parse('2026-12-24T22:00:00+09:00'), JAPAN, observer).moon);
    expect(sooner?.way).toBeGreaterThan((later?.way ?? 1) + 0.05);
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
    // A full moon is high at midnight there as well.
    const midnight = at('2026-12-24T14:00:00', 'America/New_York').moon;
    expect(Math.abs((midnight?.way ?? 0) - 0.5)).toBeLessThan(0.06);
  });

  it('takes the time of Japan if the browser does not know the time zone', () => {
    expect(at('2026-12-22T12:00:00', 'Unknown/Zone')).toEqual(at('2026-12-22T12:00:00'));
  });

  it('changes without a jump, from minute to minute of a day', () => {
    // Two seasons, and the days of a whole month of the moon: from new to new, with all that is between.
    const days = ['2026-06-21', '2026-12-22'];
    for (let day = 9; day <= 31; day += 2) days.push(`2026-12-${String(day).padStart(2, '0')}`);
    for (const day of [2, 4, 6, 7, 8]) days.push(`2027-01-0${day}`);
    let moons = 0;
    for (const day of days) {
      let last = at(`${day}T00:00:00`);
      const phases = [last.from];
      for (let minute = 1; minute <= 24 * 60; minute++) {
        const now = hourAt(Date.parse(`${day}T00:00:00+09:00`) + minute * MINUTE, JAPAN);
        for (const part of [
          now.part,
          now.sun,
          now.stars,
          now.moon?.way ?? 0,
          now.moon?.clear ?? 0,
        ]) {
          expect(part).toBeGreaterThanOrEqual(0);
          expect(part).toBeLessThanOrEqual(1);
        }
        expect(Math.abs(now.stars - last.stars)).toBeLessThan(0.02);
        // One that is up moves slowly, and only one that is not goes to where it comes up.
        if (now.isDay) expect(Math.abs(now.sun - last.sun)).toBeLessThan(0.01);
        // The moon comes and goes while it can hardly be seen.
        expect(Math.abs((now.moon?.clear ?? 0) - (last.moon?.clear ?? 0))).toBeLessThan(0.05);
        if (now.moon && last.moon) {
          expect(now.moon.way).toBeGreaterThan(last.moon.way);
          expect(now.moon.way - last.moon.way).toBeLessThan(0.01);
          expect(Math.abs(now.moon.lit - last.moon.lit)).toBeLessThan(0.001);
        }
        if (now.moon && !last.moon) moons++;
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
    expect(moons).toBeGreaterThan(10);
  });
});
