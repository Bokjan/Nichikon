import { describe, expect, it } from 'vitest';
import { moonUpAt, phaseAt } from './moon';
import { MIDDLE_OF_JAPAN } from './observer';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
/** By the clock of Japan. */
const at = (time: string) => Date.parse(`${time}:00+09:00`);

// All times are those that the National Astronomical Observatory of Japan has published for 2026.

describe('the phases of the moon', () => {
  it.each([
    ['new', 0, '2026-01-19T04:52'],
    ['the first quarter', 90, '2026-01-26T13:47'],
    ['full', 180, '2026-03-03T20:38'],
    ['the last quarter', 270, '2026-05-10T06:10'],
    ['new', 0, '2026-08-13T02:37'],
    ['full', 180, '2026-08-28T13:19'],
    ['the last quarter', 270, '2026-12-01T15:09'],
    ['new', 0, '2026-12-09T09:52'],
    ['the first quarter', 90, '2026-12-17T14:43'],
    ['full', 180, '2026-12-24T10:28'],
  ])('are right to ten minutes: %s (%i degrees) on %s', (_, ahead, time) => {
    /** How far it is beyond that phase, in degrees from -180 to 180. */
    const beyond = (minutes: number) =>
      ((phaseAt(at(time) + minutes * MINUTE).ahead - ahead + 540) % 360) - 180;
    expect(beyond(-10)).toBeLessThan(0);
    expect(beyond(10)).toBeGreaterThan(0);
  });

  it('have as much light as belongs to them, on the side that belongs to them', () => {
    expect(phaseAt(at('2026-12-09T09:52')).lit).toBeLessThan(0.01);
    expect(phaseAt(at('2026-12-24T10:28')).lit).toBeGreaterThan(0.99);
    const [first, last] = ['2026-12-17T14:43', '2026-12-31T03:59'].map((time) => phaseAt(at(time)));
    expect(first?.lit).toBeCloseTo(0.5, 2);
    expect(last?.lit).toBeCloseTo(0.5, 2);
    expect([first?.isWaxing, last?.isWaxing]).toEqual([true, false]);
  });
});

const TOKYO = { latitude: 35.6581, longitude: 139.7414 };
const NAGOYA = { latitude: 35.1667, longitude: 136.9167 };
const NEMURO = { latitude: 43.3333, longitude: 145.5833 };

describe('the rise and the set of the moon', () => {
  it.each([
    // Before and after 2 December, on which it does not rise, and 18 December, on which it does not set.
    ['Tokyo', TOKYO, '2026-12-01T23:45', '2026-12-02T12:22'],
    ['Tokyo', TOKYO, '2026-12-03T00:49', '2026-12-03T12:48'],
    ['Tokyo', TOKYO, '2026-12-16T11:08', '2026-12-16T22:58'],
    ['Tokyo', TOKYO, '2026-12-17T11:32', '2026-12-17T23:59'],
    ['Tokyo', TOKYO, '2026-12-18T11:58', '2026-12-19T01:01'],
    // Up for as short and as long as it can be in that month.
    ['Tokyo', TOKYO, '2026-12-10T07:46', '2026-12-10T17:07'],
    ['Tokyo', TOKYO, '2026-12-23T15:24', '2026-12-24T06:56'],
    ['Nagoya', NAGOYA, '2026-06-07T23:50', '2026-06-08T11:27'],
    ['Nagoya', NAGOYA, '2026-06-15T04:06', '2026-06-15T19:38'],
    ['Nagoya', NAGOYA, '2026-06-22T12:11', '2026-06-22T23:59'],
    ['Nagoya', NAGOYA, '2026-06-29T18:57', '2026-06-30T04:20'],
    ['Nemuro', NEMURO, '2026-12-10T07:54', '2026-12-10T16:12'],
    ['Nemuro', NEMURO, '2026-12-23T14:28', '2026-12-24T07:02'],
  ])('are right to three minutes in %s from %s to %s', (_, observer, rise, set) => {
    // From any time between, it is the same.
    for (const time of [at(rise) + 5 * MINUTE, at(set) - 5 * MINUTE]) {
      const up = moonUpAt(time, observer);
      expect(Math.abs((up?.rise ?? 0) - at(rise))).toBeLessThan(3 * MINUTE);
      expect(Math.abs((up?.set ?? 0) - at(set))).toBeLessThan(3 * MINUTE);
    }
    expect(moonUpAt(at(rise) - 5 * MINUTE, observer)).toBeNull();
    expect(moonUpAt(at(set) + 5 * MINUTE, observer)).toBeNull();
  });

  it('come once in about 25 hours, in all of a year', () => {
    let rises = 0;
    let last = 0;
    for (let time = at('2026-01-01T00:00'); time < at('2027-01-01T00:00'); time += HOUR) {
      const rise = moonUpAt(time, MIDDLE_OF_JAPAN)?.rise;
      if (!rise || rise - last < MINUTE) continue;
      if (last > 0) expect(Math.abs((rise - last) / HOUR - 24.8)).toBeLessThan(0.8);
      last = rise;
      rises++;
    }
    // 365 days have 353 of them or one more or less.
    expect(Math.abs(rises - 353)).toBeLessThanOrEqual(1);
  });
});
