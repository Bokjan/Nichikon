import { describe, expect, it } from 'vitest';
import { energyOf } from '../test/server';
import { hourNames, hoursOfDay, hoursOfItems } from './hours';

const TOKYO = 'Asia/Tokyo';
const BERLIN = 'Europe/Berlin';

/** So many of them that follow each other, all of the same length. */
const startsFrom = (start: string, count: number, minutes = 60) =>
  Array.from({ length: count }, (_, index) => Date.parse(start) + index * minutes * 60_000);

/** The first hours of a day as the server gives them. */
const itemsFrom = (start: string, count: number) =>
  startsFrom(start, count).map((time) => ({
    ...energyOf('2026-12-10'),
    start: new Date(time).toISOString(),
    end: new Date(time + 3_600_000).toISOString(),
  }));

describe('the names of the hours', () => {
  const names = (start: string, count: number, timeZone: string, minutes = 60) =>
    hourNames(startsFrom(start, count, minutes), timeZone);

  it('are those of the home, on any day', () => {
    expect(names('2026-12-09T15:00:00Z', 24, TOKYO).slice(-2)).toEqual(['22時', '23時']);
    expect(names('2026-03-28T23:00:00Z', 4, BERLIN)).toEqual(['0時', '1時', '3時', '4時']);
    expect(names('2026-10-24T22:00:00Z', 5, BERLIN)).toEqual([
      ...['0時', '1時', '2時', '2時（2 回目）', '3時'],
    ]);
  });

  it('have minutes if they do not begin with an hour', () => {
    expect(names('2026-04-04T14:30:00Z', 2, 'Australia/Lord_Howe', 30)).toEqual([
      '1:30',
      '1:30（2 回目）',
    ]);
  });

  it('say that they are in UTC if this browser does not know better', () => {
    expect(names('2026-12-09T15:00:00Z', 1, 'Mars/Olympus')).toEqual(['15:00 UTC']);
  });
});

describe('the hours of a day', () => {
  const NEXT = '2026-12-11';

  it('end where the next one begins, and the last one with the day', () => {
    const hours = hoursOfItems(itemsFrom('2026-12-09T15:00:00Z', 24), TOKYO);
    expect(hours[13]).toEqual({ from: '13時', to: '14時', clock: 13 });
    expect(hours[23]).toEqual({ from: '23時', to: '24時', clock: 23 });
    // The present one is not the last one of its day.
    expect(hoursOfItems(itemsFrom('2026-12-09T15:00:00Z', 3), TOKYO)[2]?.to).toBe('3時');
  });

  it('have those that are still to come', () => {
    const hours = hoursOfDay(itemsFrom('2026-12-09T15:00:00Z', 3), NEXT, TOKYO);
    expect(hours.map(({ clock }) => clock)).toEqual(Array.from({ length: 24 }, (_, hour) => hour));
    expect(hoursOfDay([], NEXT, TOKYO)).toEqual([]);
  });

  it('are 23 or 25 where the clocks change', () => {
    const spring = hoursOfDay(itemsFrom('2026-03-28T23:00:00Z', 1), '2026-03-30', BERLIN);
    expect(spring).toHaveLength(23);
    expect(spring.slice(1, 3)).toEqual([
      { from: '1時', to: '3時', clock: 1 },
      { from: '3時', to: '4時', clock: 3 },
    ]);
    const autumn = hoursOfDay(itemsFrom('2026-10-24T22:00:00Z', 1), '2026-10-26', BERLIN);
    expect(autumn).toHaveLength(25);
    // It comes again, so that its number alone would not tell which one it is.
    expect(autumn[3]).toEqual({ from: '2時（2 回目）', to: '3時', clock: null });
    expect(autumn.at(-1)).toEqual({ from: '23時', to: '24時', clock: 23 });
  });

  it('are cut at the full hours again after a change by half of one', () => {
    // 2:00 becomes 1:30 there.
    const hours = hoursOfDay(
      itemsFrom('2026-04-04T13:00:00Z', 1),
      '2026-04-06',
      'Australia/Lord_Howe',
    );
    expect(hours.slice(0, 5).map(({ from }) => from)).toEqual([
      ...['0時', '1時', '1:30', '2時', '3時'],
    ]);
    expect(hours.at(-1)?.to).toBe('24時');
  });

  it('are 24 if this browser does not know the time zone', () => {
    const hours = hoursOfDay(itemsFrom('2026-12-09T15:00:00Z', 2), NEXT, 'Mars/Olympus');
    expect(hours).toHaveLength(24);
    expect(hours[0]).toEqual({ from: '15:00 UTC', to: '16:00 UTC', clock: null });
  });
});
