import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../../api/client';
import { addDays, startOf } from '../../format';
import { energyOf } from '../../test/server';
import { averageOf, highestOf, isWeekend, LEAST_DAYS } from './average';
import { EMPTY, heatOf, meanOf, placesOf, UNKNOWN } from './heat';
import { cellValue, heatText } from './hoursText';
import { HOURS, type Hour, hoursOf } from './knownHours';

const HOUR = 3_600_000;
const TOKYO = 'Asia/Tokyo';
const house = (item: EnergyItem) => item.house_wh;
const days = (from: string, count: number) => ({ from, to: addDays(from, count) });

interface Given {
  from?: string;
  count?: number;
  timeZone?: string;
  /** What is different in an hour, counted from the start. */
  change?: (index: number) => Partial<EnergyItem>;
  /** The hours that have begun. Unless given, all of them, and all are over. */
  begun?: number;
  first?: string | null;
}

/** What the server says of each hour, and what is made of that. By default, each has as many Wh as its number. */
function hours(given: Given = {}): { hours: Hour[]; count: number } {
  const { from = '2026-06-01', count = 1, timeZone = TOKYO, change = () => ({}) } = given;
  const { first = null } = given;
  const [start, end] = [startOf(from, timeZone), startOf(addDays(from, count), timeZone)];
  const all = (end - start) / HOUR;
  const begun = given.begun ?? all;
  const asked = given.begun === undefined ? end + 10 * HOUR : start + (begun - 0.5) * HOUR;
  const items = Array.from({ length: begun }, (_, index): EnergyItem => {
    const until = Math.min(start + (index + 1) * HOUR, asked);
    return {
      ...energyOf(from, {
        ...{
          pv_wh: 0,
          house_wh: index * 100,
          bought_wh: 0,
          sold_wh: 0,
          has_data: true,
          samples: 60,
        },
        energy_until: new Date(until).toISOString(),
        ...change(index),
      }),
      start: new Date(start + index * HOUR).toISOString(),
      end: new Date(start + (index + 1) * HOUR).toISOString(),
    };
  });
  return { hours: hoursOf(days(from, count), items, asked, { first }, timeZone), count };
}
const places = (given?: Given) => {
  const { hours: all, count } = hours(given);
  return placesOf(all, count);
};
const NOTHING = {
  ...{ pv_wh: null, house_wh: null, bought_wh: null, sold_wh: null },
  ...{ has_data: false, energy_until: null, samples: 0 },
};

describe('the hours of a period', () => {
  it('are known if they are over and have nothing but their own energy', () => {
    const known = (change: Partial<EnergyItem>) => hours({ change: () => change }).hours[5]?.known;
    expect(known({})).toBe('whole');
    expect(known(NOTHING)).toBe('nothing');
    expect(known({ gap_from: '2026-05-31T12:00:00Z' })).toBe('partly');
    expect(known({ device_replaced: true })).toBe('partly');
    expect(known({ resets: 1 })).toBe('partly');
    expect(known({ implausible: 1 })).toBe('partly');
    expect(known({ energy_until: '2026-05-31T20:10:00Z' })).toBe('partly');
    // What the server knows about modes does not change the energy.
    expect(known({ restrained: 60, faulty: 60 })).toBe('whole');
  });

  it('are open as long as they are not over', () => {
    expect(hours({ begun: 3 }).hours.map(({ known }) => known)).toEqual(['whole', 'whole', 'open']);
  });

  it('are before the first reading only at the start of the home', () => {
    const change = (index: number) => (index < 3 ? NOTHING : {});
    const known = (first: string | null) =>
      hours({ change, first })
        .hours.slice(0, 5)
        .map(({ known }) => known);
    expect(known('2026-06-01').slice(0, 3)).toEqual(['before', 'before', 'before']);
    expect(known('2026-05-20').slice(0, 3)).toEqual(['nothing', 'nothing', 'nothing']);
    expect(known('2026-06-01')[4]).toBe('whole');
  });

  it.each([
    ['has 23 of them when the clocks go forward', '2026-03-08', 23, 2, 0],
    ['has 25 of them when the clocks go back', '2026-11-01', 25, 1, 2],
  ])('a day %s', (_, date, count, hour, there) => {
    const given = { from: addDays(date, -1), count: 3, timeZone: 'America/New_York' };
    const all = places(given);
    expect(all.flat()).toHaveLength(48 + count);
    expect(all.map((place) => place.length).filter((length) => length !== 1)).toEqual([there]);
    expect(all[HOURS + hour]).toHaveLength(there);
    // The day after it is where it belongs.
    expect(all[2 * HOURS]?.[0]?.item.house_wh).toBe((24 + count) * 100);
  });

  it('of a year are all at their places', () => {
    const all = places({
      from: '2026-01-01',
      count: 365,
      change: (index) => ({ house_wh: index }),
    });
    expect(all).toHaveLength(8760);
    expect(
      all.every((place, index) => place.length === 1 && place[0]?.item.house_wh === index),
    ).toBe(true);
  });
});

describe('the steps of colour', () => {
  const heat = (values: (number | null)[], given: Given = {}) =>
    heatOf(
      places({
        count: values.length / 24,
        ...given,
        change: (index) => ({ house_wh: values[index] ?? null }),
      }),
      house,
    );
  const some = (...values: number[]) => [...values, ...new Array(24 - values.length).fill(0)];

  it('have one of their own for what is shown as 0.0, and begin above that', () => {
    const { cells, size } = heat(some(0, 49, 50, 99, 100, 199, 599, 600));
    expect(size).toBe(100);
    expect([...cells.slice(0, 8)]).toEqual([0, 0, 1, 1, 2, 2, 6, 6]);
    expect([...heat(some(-30)).cells.slice(0, 1)]).toEqual([0]);
  });

  it('are the smallest round ones that reach the highest value', () => {
    expect(heat(some(600)).size).toBe(100);
    expect(heat(some(601)).size).toBe(200);
    expect(heat(some(2205)).size).toBe(400);
    expect(heat(some(4014)).size).toBe(800);
    expect(heat(some(1_000_000)).size).toBe(20_000);
    expect(heat(some()).size).toBe(100);
  });

  it('do not follow a single hour that has far more than all others', () => {
    const month = new Array(30 * 24).fill(550);
    month[100] = 9000;
    const { cells, size } = heat(month);
    expect(size).toBe(100);
    expect(cells[100]).toBe(6);
  });

  it('leave out one hour of a hundred that have something, but not two', () => {
    // Nothing at night must not make room for more of them.
    const day = (high: number) => [
      ...new Array(100 - high).fill(550),
      ...new Array(high).fill(1100),
    ];
    const night = new Array(140).fill(0);
    expect(heat([...day(1), ...night]).size).toBe(100);
    expect(heat([...day(2), ...night]).size).toBe(200);
  });

  it('do not count hours of which nobody knows how much was in them', () => {
    const { cells, size } = heatOf(
      places({
        begun: 20,
        first: '2026-06-01',
        change: (index) => {
          if (index < 2) return NOTHING;
          if (index === 6) return { house_wh: null, energy_until: null };
          return index === 5
            ? { house_wh: 8000, gap_from: '2026-05-31T18:00:00Z' }
            : { house_wh: 300 };
        },
      }),
      house,
    );
    expect(size).toBe(100);
    // Before the first reading, at the present, and later than that, there is nothing to miss.
    expect([...cells.slice(0, 2)]).toEqual([EMPTY, EMPTY]);
    expect([...cells.slice(4, 8)]).toEqual([4, UNKNOWN, UNKNOWN, 4]);
    expect([...cells.slice(18)]).toEqual([4, ...new Array(5).fill(EMPTY)]);
  });

  it('are those of the average if an hour came twice', () => {
    const all = places({
      ...{ from: '2026-11-01', timeZone: 'America/New_York' },
      change: (index) => ({ house_wh: index === 1 ? 200 : 400 }),
    });
    expect(meanOf(all[1] ?? [], house)).toBe(300);
    expect(meanOf([], house)).toBeNull();
  });

  it('do not go below nothing, as what is calculated can by a few Wh', () => {
    const [place = []] = places({ change: () => ({ house_wh: -30 }) });
    expect(meanOf(place, house)).toBe(0);
  });
});

describe('the average day', () => {
  // From a Monday on.
  const FROM = '2026-06-01';
  const average = (count: number, change: Given['change'], isMeant = (_: number) => true) =>
    averageOf(places({ from: FROM, count, ...(change && { change }) }), house, isMeant);

  it('tells weekends from other days', () => {
    expect([0, 1, 2, 3, 4, 5, 6, 7].filter((day) => isWeekend(FROM, day))).toEqual([5, 6]);
    // New Year's Day, on a Thursday.
    expect(isWeekend('2026-01-01', 0)).toBe(false);
  });

  it('has the average of the days that are meant, by the hour', () => {
    const change = (index: number) => ({
      house_wh: (Math.floor(index / 24) + 1) * 100 + (index % 24),
    });
    const { values, fewest, most } = average(14, change, (day) => !isWeekend(FROM, day));
    // Of 1 to 5 and 8 to 12.
    expect(values.map((value) => Math.round(value ?? 0))).toEqual(
      Array.from({ length: 24 }, (_, hour) => 650 + hour),
    );
    expect([fewest, most]).toEqual([10, 10]);
  });

  it('leaves out an hour that has the energy of a gap, and needs five days for each', () => {
    const change = (index: number) => {
      const [day, hour] = [Math.floor(index / 24), index % 24];
      if (hour === 3 && day === 0) return { house_wh: 9000, gap_from: '2026-05-30T00:00:00Z' };
      if (hour === 4 && day < 2) return NOTHING;
      return { house_wh: 100 };
    };
    const { values, fewest, most } = average(LEAST_DAYS + 1, change);
    expect(values.slice(2, 6)).toEqual([100, 100, null, 100]);
    expect([fewest, most]).toEqual([4, 6]);
    expect(average(LEAST_DAYS - 1, change).values).toEqual(new Array(24).fill(null));
  });

  it('has a highest hour only once all of them are known', () => {
    const evening = (index: number) => ({ house_wh: index % 24 === 18 ? 1200 : 300 });
    expect(highestOf(average(5, evening))).toEqual({ hours: [18], value: 1200 });
    // At 10:00 of the fifth day, the evening has four days, and the morning would win.
    const early = averageOf(
      places({ from: FROM, count: 30, begun: 4 * 24 + 11, change: evening }),
      house,
      () => true,
    );
    expect([early.values[3], early.values[18]]).toEqual([300, null]);
    expect(highestOf(early)).toBeNull();
  });

  it('has no clear winner if others look the same', () => {
    const highest = (...values: number[]) =>
      highestOf(average(5, (index) => ({ house_wh: values[index % 24] ?? 100 })));
    // 1.0 is what is shown of both.
    expect(highest(1040, 960)?.hours).toEqual([0, 1]);
    expect(highest(1040, 949)?.hours).toEqual([0]);
    expect(highest(1000, 1000, 1000)?.hours).toHaveLength(3);
    expect(highest(1000, 1000, 1000, 1000)).toBeNull();
    expect(highestOf(average(5, () => ({ house_wh: 40 })))).toBeNull();
  });
});

describe('what the colours say in words', () => {
  const FROM = '2026-06-01';
  const say = (given: Given, hasUnknown = false) =>
    heatText(given.from ?? FROM, places({ from: FROM, ...given }), house, '消費', hasUnknown);
  const usual = (index: number) => ({ house_wh: index % 24 === 18 ? 1200 : 300 });

  it('is what is usual, and the highest hour', () => {
    const change = (index: number) => (index === 30 ? { house_wh: 2000 } : usual(index));
    expect(say({ count: 5, change })).toBe(
      '平均すると18時～19時が最も多く、1時間あたり1.2 kWhです。消費が最も多かったのは、6月2日（火）の6時～7時で、2.0 kWhです。',
    );
    expect(say({ count: 5, change }, true)).toContain(
      'です。量が分かる時間の中で、消費が最も多かったのは、6月2日',
    );
  });

  it('takes hours that follow each other for one time', () => {
    const change = (index: number) => ({ house_wh: [3, 18, 19].includes(index % 24) ? 1200 : 300 });
    expect(say({ count: 5, change })).toContain('平均すると3時～4時と18時～20時が最も多く');
  });

  it('claims nothing that a few days cannot support', () => {
    const change = usual;
    expect(say({ count: 30, begun: 5 * 24 - 2, change })).not.toContain('平均');
    expect(say({ count: 30, begun: 5 * 24 + 1, change })).toContain('平均すると18時～19時');
    // 24 hours that are over, and one that goes on.
    expect(say({ count: 30, begun: 25, change })).toBe(
      '消費が最も多かったのは、6月1日（月）の18時～19時で、1.2 kWhです。',
    );
    expect(say({ count: 30, begun: 24, change })).toBe('');
    expect(say({ count: 30, begun: 0, change })).toBe('');
  });

  it('names all of the highest hours, or says how many there were', () => {
    const highest = (count: number) => (index: number) => ({
      house_wh: index < count ? 1010 - 10 * index : 300,
    });
    expect(say({ change: highest(2) })).toBe(
      '消費が最も多かったのは、6月1日（月）の0時～1時と1時～2時で、それぞれ1.0 kWhです。',
    );
    expect(say({ change: highest(4) })).toBe('1時間の消費の最大は1.0 kWhで、4回ありました。');
    expect(say({ change: () => ({ house_wh: 49 }) })).toBe('');
  });

  it.each([
    ['one day', [18], '6月1日（月）の18時～19時で、2.0 kWh'],
    ['two days', [18, 42], '6月1日（月）・2日（火）の18時～19時で、それぞれ2.0 kWh'],
    [
      'three days',
      [18, 66, 114],
      '6月1日（月）・3日（水）・5日（金）の18時～19時で、それぞれ2.0 kWh',
    ],
    [
      'different hours',
      [18, 67],
      '6月1日（月）の18時～19時と6月3日（水）の19時～20時で、それぞれ2.0 kWh',
    ],
    [
      'an hour of two days and another one',
      [18, 40, 66],
      '6月1日（月）・3日（水）の18時～19時と6月2日（火）の16時～17時で、それぞれ2.0 kWh',
    ],
    [
      'two hours of one day and one of another',
      [18, 19, 42],
      '6月1日（月）・2日（火）の18時～19時と6月1日（月）の19時～20時で、それぞれ2.0 kWh',
    ],
    [
      'two months',
      [18, 30 * 24 + 18, 31 * 24 + 18],
      '6月1日（月）・7月1日（水）・2日（木）の18時～19時で、それぞれ2.0 kWh',
    ],
  ])('names days with the same hour together: %s', (_, highest, expected) => {
    const change = (index: number) => ({ house_wh: highest.includes(index) ? 2000 : 300 });
    expect(say({ count: 40, change })).toContain(`消費が最も多かったのは、${expected}です。`);
  });

  it('counts more than three days', () => {
    const change = (index: number) => ({ house_wh: index % 24 === 18 && index < 96 ? 2000 : 300 });
    expect(say({ count: 40, change })).toContain('1時間の消費の最大は2.0 kWhで、4回ありました。');
  });
});

describe('an hour that came twice', () => {
  const twice = (...change: Partial<EnergyItem>[]) =>
    cellValue(
      places({
        ...{ from: '2026-11-01', timeZone: 'America/New_York' },
        change: (index) => change[index - 1] ?? {},
      })[1] ?? [],
      house,
    );
  const GAP = { house_wh: 900, gap_from: '2026-10-31T12:00:00Z' };

  it('has the average, or the only one that is known', () => {
    expect(twice({ house_wh: 200 }, { house_wh: 400 })).toEqual({
      ...{
        value: '0.3 kWh',
        notes: ['時計を戻した日のため、この時刻は2回ありました。表示しているのは、その平均です。'],
      },
    });
    for (const change of [
      [{ house_wh: 200 }, GAP],
      [NOTHING, { house_wh: 200 }],
    ]) {
      expect(twice(...change)).toEqual({
        value: '0.2 kWh',
        notes: [
          '時計を戻した日のため、この時刻は2回ありました。表示しているのは、量が分かる1回分です。',
        ],
      });
    }
    expect(twice(GAP, NOTHING)).toEqual({
      value: null,
      notes: ['時計を戻した日のため、この時刻は2回ありましたが、どちらも量が分かりません。'],
    });
  });
});
