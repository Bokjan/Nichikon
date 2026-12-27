import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../api/client';
import { addDays, NONE } from '../format';
import { energyOf } from '../test/server';
import {
  type Compare,
  chosenName,
  columnNames,
  commonOf,
  compareOn,
  compareSearch,
  compareSides,
  dayIn,
  labelOf,
  longestNameOf,
  nameOf,
  offered,
  otherOf,
  otherTitle,
  paleName,
  partText,
  readCompare,
  sameHours,
  sideOf,
  yearText,
} from './compare';
import { type Kind, periodOf } from './period';

const HOUR = 3_600_000;
const TOKYO = 'Asia/Tokyo';

describe('the choice', () => {
  it('is in the address, and what means nothing there is none', () => {
    expect(
      ['?compare=previous', '?a=1&compare=year', '?compare=all', ''].map((search) =>
        readCompare(search),
      ),
    ).toEqual(['previous', 'year', null, null]);
    expect([compareSearch('year'), compareSearch(null)]).toEqual(['?compare=year', '']);
  });

  it('can be a day, unless there is no such day or it has not come yet', () => {
    const read = (value: string) => readCompare(`?compare=${value}`, '2026-12-24');
    expect(['2026-12-03', '2026-12-24', '2024-02-29', '2001-01-01'].map(read)).toEqual([
      ...['2026-12-03', '2026-12-24', '2024-02-29', '2001-01-01'],
    ]);
    const wrong = ['2026-12-25', '2026-02-29', '2026-12-3', '2026-12', '0026-12-03', 'x', ''];
    expect(wrong.map(read)).toEqual(wrong.map(() => null));
    expect(compareSearch(compareOn('2026-12-03'))).toBe('?compare=2026-12-03');
    expect(compareOn('2026-02-30')).toBeNull();
  });

  it('stays the same for each kind of period as far as it has one', () => {
    const values = (['day', 'week', 'month', 'year', 'all'] as Kind[]).map((kind) =>
      [offered(kind, 'previous'), offered(kind, 'year')].join(),
    );
    // The year before a year is both.
    expect(values).toEqual(['previous,year', 'previous,year', 'previous,year', 'year,year', ',']);
    expect(offered('day', null)).toBeNull();
    expect([offered('year', '2026-12-03'), offered('all', '2026-12-03')]).toEqual([
      ...['2026-12-03', null],
    ]);
  });
});

describe('the other period', () => {
  const other = (kind: Kind, date: string, compare: Compare) => {
    const period = otherOf(periodOf(kind, date), compare);
    return period && `${period.from} ${period.to}`;
  };

  it('is the one before', () => {
    expect(other('day', '2026-01-01', 'previous')).toBe('2025-12-31 2026-01-01');
    expect(other('day', '2024-03-01', 'previous')).toBe('2024-02-29 2024-03-01');
    expect(other('week', '2026-01-01', 'previous')).toBe('2025-12-22 2025-12-29');
    expect(other('month', '2026-03-31', 'previous')).toBe('2026-02-01 2026-03-01');
    expect(other('month', '2026-01-31', 'previous')).toBe('2025-12-01 2026-01-01');
    expect(other('year', '2024-02-29', 'previous')).toBe('2023-01-01 2024-01-01');
  });

  it('is the same one of the year before', () => {
    expect(other('day', '2026-12-24', 'year')).toBe('2025-12-24 2025-12-25');
    expect(other('month', '2024-02-29', 'year')).toBe('2023-02-01 2023-03-01');
    expect(other('all', '2026-12-24', 'year')).toBeNull();
  });

  it('is the one that contains the day that was chosen, wherever one is', () => {
    expect(other('day', '2026-12-24', '2024-02-29')).toBe('2024-02-29 2024-03-01');
    expect(other('day', '2024-02-29', '2026-12-03')).toBe('2026-12-03 2026-12-04');
    // A Sunday.
    expect(other('week', '2026-01-01', '2026-12-06')).toBe('2026-11-30 2026-12-07');
    expect(other('month', '2024-02-29', '2026-12-31')).toBe('2026-12-01 2027-01-01');
    expect(other('year', '2020-05-01', '2024-02-29')).toBe('2024-01-01 2025-01-01');
    expect(other('all', '2020-05-01', '2024-02-29')).toBeNull();
  });

  it('does not exist for the 29th of February', () => {
    expect(other('day', '2024-02-29', 'year')).toBeNull();
    expect(other('day', '2025-02-28', 'year')).toBe('2024-02-28 2024-02-29');
  });

  it('has the same days of the week for a week, also around New Year', () => {
    expect(other('week', '2026-12-24', 'year')).toBe('2025-12-22 2025-12-29');
    expect(other('week', '2026-01-01', 'year')).toBe('2024-12-30 2025-01-06');
  });
});

describe('the same part of both', () => {
  const common = (kind: Kind, date: string, today: string, compare: Compare = 'previous') => {
    const period = periodOf(kind, date);
    const other = otherOf(period, compare);
    const parts = other && commonOf(period, other, today);
    if (parts?.by !== 'days') return parts?.by ?? null;
    const { here, there, isWhole } = parts;
    return `${here.from} ${here.to} / ${there.from} ${there.to}${isWhole ? ' whole' : ''}`;
  };

  it('is all of both if they are over', () => {
    expect(common('month', '2026-11-05', '2026-12-01')).toBe(
      '2026-11-01 2026-12-01 / 2026-10-01 2026-11-01 whole',
    );
  });

  it('is of hours for the present day, and of all of it for others', () => {
    expect(common('day', '2026-12-24', '2026-12-24')).toBe('hours');
    expect(common('day', '2026-12-23', '2026-12-24')).toContain('whole');
    expect(common('day', '2026-12-25', '2026-12-24')).toBeNull();
  });

  it('ends with yesterday', () => {
    expect(common('month', '2026-12-24', '2026-12-24')).toBe(
      '2026-12-01 2026-12-24 / 2026-11-01 2026-11-24',
    );
    // Thursday, so three days are over.
    expect(common('week', '2026-12-24', '2026-12-24', 'year')).toBe(
      '2026-12-21 2026-12-24 / 2025-12-22 2025-12-25',
    );
    expect(common('year', '2026-12-24', '2026-12-24')).toBe(
      '2026-01-01 2026-12-24 / 2025-01-01 2025-12-24',
    );
  });

  it('does not exist on the first day', () => {
    expect(common('month', '2026-12-01', '2026-12-01')).toBeNull();
    expect(common('year', '2026-01-01', '2026-01-01')).toBeNull();
    expect(common('month', '2026-12-02', '2026-12-02')).toBe(
      '2026-12-01 2026-12-02 / 2026-11-01 2026-11-02',
    );
  });

  it('ends as early if the other one is that which is not over', () => {
    expect(common('day', '2026-12-23', '2026-12-24', '2026-12-24')).toBe('hours');
    // Thursday.
    expect(common('week', '2026-12-10', '2026-12-24', '2026-12-24')).toBe(
      '2026-12-07 2026-12-10 / 2026-12-21 2026-12-24',
    );
    expect(common('month', '2026-11-05', '2026-12-24', '2026-12-24')).toBe(
      '2026-11-01 2026-11-24 / 2026-12-01 2026-12-24',
    );
    // By the date, across the 29th of February of one of them.
    expect(common('year', '2024-11-05', '2026-12-24', '2026-12-24')).toBe(
      '2024-01-01 2024-12-24 / 2026-01-01 2026-12-24',
    );
    expect(common('year', '2021-11-05', '2024-03-01', '2024-01-05')).toBe(
      '2021-01-01 2021-03-01 / 2024-01-01 2024-03-01',
    );
    expect(common('month', '2026-02-05', '2026-03-31', '2026-03-01')).toBe(
      '2026-02-01 2026-03-01 / 2026-03-01 2026-03-31',
    );
    // On its first day, nothing is over of it.
    expect(common('month', '2026-11-05', '2026-12-01', '2026-12-01')).toBeNull();
    expect(common('week', '2026-12-10', '2026-12-21', '2026-12-21')).toBeNull();
  });

  it('is all of both if a later one is over, whatever their lengths', () => {
    expect(common('month', '2026-02-05', '2026-12-24', '2026-10-31')).toBe(
      '2026-02-01 2026-03-01 / 2026-10-01 2026-11-01 whole',
    );
    expect(common('day', '2026-02-05', '2026-12-24', '2026-12-23')).toContain('whole');
  });

  it('ends with a shorter month', () => {
    expect(common('month', '2026-03-31', '2026-03-31')).toBe(
      '2026-03-01 2026-03-31 / 2026-02-01 2026-03-01',
    );
  });

  it('is up to the same date in a leap year, and not up to as many days', () => {
    expect(common('year', '2024-06-01', '2024-06-01')).toBe(
      '2024-01-01 2024-06-01 / 2023-01-01 2023-06-01',
    );
    expect(common('year', '2024-03-01', '2024-03-01')).toBe(
      '2024-01-01 2024-03-01 / 2023-01-01 2023-03-01',
    );
    expect(common('year', '2025-03-01', '2025-03-01')).toBe(
      '2025-01-01 2025-03-01 / 2024-01-01 2024-02-29',
    );
  });

  it('is said in words', () => {
    const text = (kind: Kind, today: string) => {
      const period = periodOf(kind, today);
      const other = otherOf(period, 'year');
      const parts = other && commonOf(period, other, today);
      return parts?.by === 'days' ? partText(kind, parts.here) : null;
    };
    expect(text('month', '2026-12-24')).toBe('1日～23日');
    expect(text('month', '2026-12-02')).toBe('1日');
    expect(text('week', '2026-12-24')).toBe('月曜日～水曜日');
    expect(text('week', '2026-12-22')).toBe('月曜日');
    expect(text('year', '2026-12-24')).toBe('1月1日～12月23日');
    expect(text('year', '2026-01-02')).toBe('1月1日');
  });
});

/** The hours of a day, each with this much energy. */
const hoursOf = (
  date: string,
  count = 24,
  change: (hour: number) => Partial<EnergyItem> = () => ({}),
) =>
  Array.from({ length: count }, (_, hour) => {
    const start = Date.parse(`${date}T00:00:00+09:00`) + hour * HOUR;
    const [from, end] = [start, start + HOUR].map((time) => new Date(time).toISOString()) as [
      string,
      string,
    ];
    return {
      ...energyOf(date, { ...KNOWN, samples: 60 }),
      ...{ start: from, end, energy_until: end, gap_from: from },
      ...change(hour),
    };
  });
const KNOWN = {
  ...{ pv_wh: 1000, house_wh: 2000, bought_wh: 1500, sold_wh: 500 },
  ...{ charged_wh: 100, discharged_wh: 200, has_data: true },
};

describe('the same hours', () => {
  const at = (time: string) => Date.parse(`2026-12-24T${time}:00+09:00`);

  it('are those that were over, and counted, when they were fetched', () => {
    const hours = (time: string) => {
      const count = Number.parseInt(time, 10) + 1;
      const same = sameHours(
        ...[hoursOf('2026-12-24', count), hoursOf('2026-12-23'), at(time), TOKYO],
      );
      return same && [same.here.length, same.there.length, same.text];
    };
    expect(hours('14:35')).toEqual([14, 14, '0時～14時']);
    expect(hours('14:01')).toEqual([13, 13, '0時～13時']);
    expect(hours('14:02')).toEqual([14, 14, '0時～14時']);
    expect(hours('01:01')).toBeNull();
    expect(hours('00:30')).toBeNull();
  });

  it('are the same by the clock when that is changed on one of the days', () => {
    // In Berlin, there was no 2:00 on the 29th of March.
    const hours = (first: string, count: number) =>
      Array.from({ length: count }, (_, index) => {
        const start = Date.parse(first) + index * HOUR;
        return energyOf('2026-03-29', {
          start: new Date(start).toISOString(),
          end: new Date(start + HOUR).toISOString(),
        });
      });
    const same = sameHours(
      hours('2026-03-28T23:00:00Z', 5),
      hours('2026-03-27T23:00:00Z', 24),
      Date.parse('2026-03-29T04:10:00Z'),
      'Europe/Berlin',
    );
    expect([same?.here.length, same?.there.length, same?.text]).toEqual([5, 6, '0時～6時']);
  });

  it('are only counted where the time at the home is not known', () => {
    const same = sameHours(
      ...[hoursOf('2026-12-24', 15), hoursOf('2026-12-23'), at('14:35'), 'Mars/Base'],
    );
    expect([same?.here.length, same?.there.length, same?.text]).toEqual([
      ...[14, 14, '初めの14時間'],
    ]);
  });

  it('are up to 24 at the end of the day', () => {
    const same = sameHours(
      ...[hoursOf('2026-12-24'), hoursOf('2026-12-23'), at('00:02') + DAY, TOKYO],
    );
    expect(same?.text).toBe('0時～24時');
  });
});

const DAY = 24 * HOUR;
const MINUTE = 60_000;
const NONE_KNOWN = {
  ...Object.fromEntries(Object.keys(KNOWN).map((key) => [key, null])),
  ...{ has_data: false, samples: 0, gap_from: null, energy_until: null },
};

describe('some hours as one', () => {
  const at = (hour: number, minute = 0) =>
    new Date(Date.parse('2026-12-24T00:00:00+09:00') + hour * HOUR + minute * MINUTE).toISOString();
  const sideWith = (
    count: number,
    change: (hour: number) => Partial<EnergyItem>,
    isFirst = false,
  ) => {
    const side = sideOf(hoursOf('2026-12-24', count, change), isFirst);
    if (!side) throw new Error('no hours');
    return side;
  };
  /** In hours. */
  const times = ({ before, late, cut, lost, untraced }: ReturnType<typeof sideWith>) =>
    Object.fromEntries(
      Object.entries({ before, late, cut, lost, untraced }).flatMap(([name, time]) =>
        time === 0 ? [] : [[name, time / HOUR]],
      ),
    );

  it('are added up, with nothing missing', () => {
    const side = sideWith(14, () => ({}));
    expect(side.energy).toMatchObject({ pv_wh: 14_000, bought_wh: 21_000, samples: 840 });
    expect([times(side), side.partial, side.energy.gap_from]).toEqual([{}, [], null]);
    expect(sideOf([], false)).toBeNull();
  });

  it('are not nothing where nothing is known', () => {
    const { energy } = sideWith(2, () => ({ sold_wh: null }));
    expect([energy.sold_wh, energy.pv_wh]).toEqual([null, 2000]);
  });

  it('have what is special in any of them', () => {
    const { energy } = sideWith(3, (hour) =>
      hour === 1 ? { device_replaced: true, resets: 2, implausible: 3 } : {},
    );
    expect(energy).toMatchObject({ device_replaced: true, resets: 2, implausible: 3 });
  });

  it('have nothing that is only that of the last one', () => {
    const own = {
      ...{ faulty: 5, fault_code: 7, restrained: 4, islanded: 3 },
      ...{ soc_last: 50, health_last: 98, discharge_capacity_wh: 12_000 },
    } satisfies Partial<EnergyItem>;
    const { energy } = sideWith(3, (hour) => (hour === 2 ? own : {}));
    for (const name of Object.keys(own)) expect(energy).not.toHaveProperty(name);
    expect([energy.start, energy.end]).toEqual([at(0), at(3)]);
  });

  it('begin with the first record only if that is among them', () => {
    const begin = (hour: number) => {
      if (hour < 3) return NONE_KNOWN;
      return hour === 3 ? { gap_from: null, samples: 45 } : {};
    };
    expect(times(sideWith(10, begin, true))).toEqual({ late: 3.25 });
    // Such as after a gap within the first hour. The energy before it is known.
    expect(times(sideWith(10, begin))).toEqual({});
  });

  it('end with the last hour of which something is known', () => {
    const side = sideWith(5, (hour) => {
      if (hour > 2) return NONE_KNOWN;
      return hour === 2 ? { energy_until: at(2, 30) } : {};
    });
    expect(side.energy.energy_until).toBe(at(2, 30));
    expect(times(side)).toEqual({ cut: 2.5 });
  });

  it('keep a gap that began before them, and not one between them', () => {
    const before = sideWith(5, (hour) => (hour ? {} : { gap_from: at(-14) }));
    expect([before.energy.gap_from, times(before)]).toEqual([at(-14), { before: 14 }]);
    const between = sideWith(5, (hour) => {
      if (hour === 1 || hour === 2) return NONE_KNOWN;
      return hour === 3 ? { gap_from: at(0, 50), samples: 20 } : {};
    });
    expect(times(between)).toEqual({});
  });

  it('say what was lost with a device, and only what was missing there', () => {
    const change = (hour: number): Partial<EnergyItem> => {
      if (hour === 4 || hour === 5) return NONE_KNOWN;
      if (hour === 3) return { energy_until: at(3, 15), samples: 15 };
      if (hour === 6) return { device_replaced: true, gap_from: null, samples: 45 };
      // Something else, long after it.
      return hour === 9 ? { samples: 0 } : {};
    };
    expect(times(sideWith(12, change))).toEqual({ lost: 3 });
  });

  it('say where counters cannot be followed over a gap, and only for that gap', () => {
    const change = (hour: number): Partial<EnergyItem> => {
      if (hour === 3 || hour === 4) return NONE_KNOWN;
      if (hour === 5) return { gap_from: at(2, 45), samples: 30, resets: 1 };
      return hour === 9 ? { samples: 0 } : {};
    };
    expect(times(sideWith(12, change))).toEqual({ untraced: 2.75 });
    expect(times(sideWith(12, (hour) => ({ ...change(hour), resets: 0 })))).toEqual({});
    const unreliable = sideWith(12, (hour) => ({
      ...change(hour),
      ...{ resets: 0, implausible: hour === 5 ? 1 : 0 },
    }));
    expect(times(unreliable)).toEqual({ untraced: 2.75 });
    // Without a gap, nearly nothing is missing.
    expect(times(sideWith(12, (hour) => (hour === 5 ? { resets: 1 } : {})))).toEqual({});
  });

  it('say which amounts are not known for a part of the time', () => {
    const partial = (change: (hour: number) => Partial<EnergyItem>) => sideWith(12, change).partial;
    const isGap = (hour: number) => hour >= 4 && hour < 8;
    expect(partial((hour) => (hour > 6 ? { sold_wh: null } : {}))).toEqual(['売電']);
    expect(partial((hour) => (isGap(hour) ? { sold_wh: null, bought_wh: null } : {}))).toEqual([
      ...['買電', '売電'],
    ]);
    // It is all counted after a gap of this counter.
    const counted = (hour: number) => {
      if (isGap(hour)) return { sold_wh: null };
      return hour === 8 ? { gap_from: at(3, 59) } : {};
    };
    expect(partial(counted)).toEqual([]);
    // A gap that is only the last part of that time does not have the rest.
    expect(partial((hour) => (hour === 8 ? { gap_from: at(7) } : counted(hour)))).toEqual(['売電']);
    // Where nothing is known, that is a gap of all of them.
    expect(partial((hour) => (hour > 6 ? NONE_KNOWN : {}))).toEqual([]);
  });
});

/** Some days, of which nothing is missing unless it is said. */
const daysOf = (
  from: string,
  to: string,
  change: (date: string) => Partial<EnergyItem> = () => ({}),
) => {
  const items: EnergyItem[] = [];
  for (let date = from; date < to; date = addDays(date, 1)) {
    const { start, end } = energyOf(date);
    const all = { ...KNOWN, samples: 1440, gap_from: start, energy_until: end };
    items.push(energyOf(date, { ...all, ...change(date) }));
  }
  return items;
};
/** The same as one, with this energy in all of it. */
const side = (from: string, to: string, energy: Partial<EnergyItem> = {}) => {
  const one = sideOf(daysOf(from, to), false);
  if (!one) throw new Error('no days');
  return { ...one, energy: { ...one.energy, ...KNOWN, ...energy } };
};
const NAMES = { here: 'この月', there: '前月' };
const NOVEMBER = ['2026-11-01', '2026-12-01'] as const;
const OCTOBER = ['2026-10-01', '2026-11-01'] as const;
const SEPTEMBER = ['2026-09-01', '2026-10-01'] as const;

describe('what differs', () => {
  const row = (here: Partial<EnergyItem>, there: Partial<EnergyItem>, name = '発電') => {
    const { rows } = compareSides(
      { here: side(...NOVEMBER, here), there: side(...SEPTEMBER, there) },
      NAMES,
    );
    const { difference, percent, words, unit } = rows.find((row) => row.name === name) ?? {};
    return [`${difference}${unit ?? ''}`, percent, words];
  };

  it('has a sign, a percentage and words', () => {
    expect(row({ pv_wh: 12_000 }, { pv_wh: 10_000 })).toEqual(['+2.0', '+20%', '2.0 kWh多い']);
    expect(row({ pv_wh: 8000 }, { pv_wh: 10_000 })).toEqual(['−2.0', '−20%', '2.0 kWh少ない']);
    expect(row({ pv_wh: 0 }, { pv_wh: 10_000 })).toEqual(['−10.0', '−100%', '10.0 kWh少ない']);
    expect(row({ pv_wh: 10_000 }, { pv_wh: 10_020 })).toEqual(['±0.0', null, '同じ']);
  });

  it('is that of the values that are shown', () => {
    // 1.04 and 0.96 would differ by 0.1, but both are written as 1.0.
    expect(row({ pv_wh: 1040 }, { pv_wh: 960 })[0]).toBe('±0.0');
    expect(row({ pv_wh: 1060 }, { pv_wh: 1040 })[0]).toBe('+0.1');
    // Nor is there a percentage of what is the same.
    expect(row({ pv_wh: 1040 }, { pv_wh: 1000 })).toEqual(['±0.0', null, '同じ']);
    // And 0 % would sound as if it were.
    expect(row({ pv_wh: 100_200 }, { pv_wh: 100_000 }).slice(0, 2)).toEqual(['+0.2', null]);
  });

  it('has no percentage of nearly nothing, and none that is too high to mean anything', () => {
    expect(row({ pv_wh: 1000 }, { pv_wh: 0 })).toEqual(['+1.0', null, '1.0 kWh多い']);
    expect(row({ pv_wh: 1500 }, { pv_wh: 999 })[1]).toBeNull();
    expect(row({ pv_wh: 1500 }, { pv_wh: 1000 })[1]).toBe('+50%');
    expect(row({ pv_wh: 3000 }, { pv_wh: 1000 })[1]).toBe('+200%');
    expect(row({ pv_wh: 3100 }, { pv_wh: 1000 })[1]).toBeNull();
  });

  it('is unknown if one of them is', () => {
    expect(row({ pv_wh: null }, {})).toEqual([NONE, null, '差は表示できません']);
    expect(row({}, { pv_wh: null })[0]).toBe(NONE);
  });

  it('is in points for the shares', () => {
    const [here, there] = [
      { house_wh: 10_000, bought_wh: 3000 },
      { house_wh: 10_000, bought_wh: 5000 },
    ];
    expect(row(here, there, '自給率')).toEqual(['+20ポイント', null, '20ポイント高い']);
    expect(row(there, here, '自給率')).toEqual(['−20ポイント', null, '20ポイント低い']);
    expect(row({ pv_wh: 0 }, {}, '自家消費率')[0]).toBe(NONE);
    // 69.6 and 65.4 are shown as 70 and 65.
    expect(
      row({ house_wh: 1000, bought_wh: 304 }, { house_wh: 1000, bought_wh: 346 }, '自給率')[0],
    ).toBe('+5ポイント');
  });

  it('is in points that fit the shares as they are shown', () => {
    /** Of 100 kWh, how many Wh were not bought. */
    const own = (wh: number) => ({ house_wh: 100_000, bought_wh: 100_000 - wh });
    const points = (here: number, there: number) => {
      const { rows } = compareSides(
        { here: side(...NOVEMBER, own(here)), there: side(...SEPTEMBER, own(there)) },
        NAMES,
      );
      const share = rows.find(({ name }) => name === '自給率');
      return [share?.here, share?.there, `${share?.difference}${share?.unit}`, share?.words];
    };
    const [NEARLY_ALL, LITTLE] = [99_600, 400];
    expect(points(NEARLY_ALL, 75_000)).toEqual([
      ...['99%以上', '75%', '+24ポイント', '24ポイント高い'],
    ]);
    expect(points(LITTLE, 75_000)).toEqual([...['1%未満', '75%', '−74ポイント', '74ポイント低い']]);
    expect(points(NEARLY_ALL, 98_000)[2]).toBe('+1ポイント');
    expect(points(LITTLE, 2_000)[2]).toBe('−1ポイント');
    expect(points(NEARLY_ALL, LITTLE)[2]).toBe('+98ポイント');
    // As with amounts, what looks the same is the same.
    expect(points(NEARLY_ALL, 99_300).slice(2)).toEqual(['±0ポイント', '同じ']);
    // Between these, there is less than a point or hardly more, but not nothing.
    for (const [one, other] of [
      [NEARLY_ALL, 100_000],
      [NEARLY_ALL, 99_000],
      [LITTLE, 0],
      [LITTLE, 1_000],
    ] as const) {
      expect(points(one, other).slice(2)).toEqual(['ほぼ同じ', 'ほぼ同じ']);
      expect(points(other, one).slice(2)).toEqual(['ほぼ同じ', 'ほぼ同じ']);
    }
    expect(points(100_000, 99_000)[2]).toBe('+1ポイント');
  });

  it('is not known as long as one of them is not there, which leaves the other one', () => {
    const { rows, notes } = compareSides({ here: side(...NOVEMBER), there: null }, NAMES);
    expect([rows.length, notes]).toEqual([8, []]);
    // There is no reason to be found, only nothing yet.
    expect(rows.some(({ isNoted }) => isNoted)).toBe(false);
    expect(rows[0]).toMatchObject({ here: '1.0', there: NONE, difference: NONE });
  });
});

describe('what cannot be compared', () => {
  type Change = (date: string) => Partial<EnergyItem>;
  const compared = (change: Change, isFirst = false, changeHere: Change = () => ({})) => {
    const { rows, notes } = compareSides(
      {
        here: sideOf(daysOf(...NOVEMBER, changeHere), false),
        there: sideOf(daysOf(...SEPTEMBER, change), isFirst),
      },
      NAMES,
    );
    const known = rows.filter(({ difference }) => difference !== NONE).map(({ name }) => name);
    return { notes, known: known.length, rows };
  };
  const on =
    (day: string, there: Partial<EnergyItem>, others: Change = () => ({})): Change =>
    (date) =>
      date === `2026-09-${day}` ? there : others(date);

  it('says nothing if nothing is missing', () => {
    expect(compared(() => ({}))).toMatchObject({ notes: [], known: 8 });
  });

  it('is said of different lengths, without a percentage', () => {
    const { rows, notes } = compareSides(
      { here: side(...OCTOBER, { pv_wh: 2000 }), there: side(...NOVEMBER) },
      NAMES,
    );
    expect(notes).toEqual(['期間の長さが違うため（31日と30日）、差にはその分も含まれています。']);
    expect([rows[0]?.difference, rows[0]?.percent]).toEqual(['+1.0', null]);
  });

  it('does not mind the day that a leap year has more', () => {
    const { rows, notes } = compareSides(
      {
        here: side('2024-01-01', '2025-01-01', { pv_wh: 2000 }),
        there: side('2023-01-01', '2024-01-01'),
      },
      NAMES,
    );
    expect([notes.length, rows[0]?.percent]).toEqual([0, '+100%']);
  });

  const from =
    (day: string): Change =>
    (date) =>
      date < `2026-09-${day}` ? NONE_KNOWN : {};
  const until =
    (day: string): Change =>
    (date) =>
      date > `2026-09-${day}` ? NONE_KNOWN : {};
  it.each<[string, Change, string, boolean?]>([
    ['no value', () => NONE_KNOWN, '前月の測定値はありません。'],
    [
      'the energy of a gap before it',
      on('01', { gap_from: '2026-08-30T00:00:00Z' }),
      '前月の値には、その前に測定が途切れていた間の分も含まれています。',
    ],
    ['a later beginning', from('03'), '前月は途中から測定を始めました。', true],
    ['no end', until('28'), '前月は、終わりのほうの測定が途切れています。'],
    [
      'a gap until another device came',
      on('09', { device_replaced: true, gap_from: null }, (date) =>
        '2026-09-06' < date && date < '2026-09-09' ? NONE_KNOWN : {},
      ),
      '前月の値には、機器の交換で測定が途切れた間の分は含まれていません。',
    ],
    [
      'a counter that began again in a gap',
      on('09', { gap_from: '2026-09-04T00:00:00Z', resets: 1 }, (date) =>
        '2026-09-04' < date && date < '2026-09-09' ? NONE_KNOWN : {},
      ),
      '前月の値は、測定が途切れている間の積算値が正しくないため、実際より少ない場合があります。',
    ],
  ])('has no difference, and one sentence why: %s', (_, change, text, isFirst) => {
    expect(compared(change, isFirst)).toMatchObject({ notes: [text], known: 0 });
  });

  it('counts only what is missing where a device was changed', () => {
    // An hour is lost with it, and two days are missing somewhere else.
    const { notes, known } = compared(
      on('09', { device_replaced: true, samples: 1380 }, (date) =>
        date === '2026-09-20' || date === '2026-09-21' ? { samples: 0 } : {},
      ),
    );
    expect(notes).toEqual([expect.stringMatching(/^前月：機器を交換したため/)]);
    expect(known).toBe(8);
  });

  it('counts only the gap in which a counter began again', () => {
    const { notes, known } = compared(
      on('09', { resets: 1 }, (date) => (date === '2026-09-20' ? { samples: 0 } : {})),
    );
    expect(notes).toEqual([expect.stringMatching(/^前月：機器の積算値が/)]);
    expect(known).toBe(8);
  });

  it('refers to what is beside the totals of this period, and does not say it twice', () => {
    const change: Change = (date) => {
      if (date === '2026-11-19') return { resets: 1, samples: 0 };
      return date === '2026-11-09' ? { device_replaced: true, samples: 0 } : {};
    };
    expect(compared(() => ({}), false, change)).toMatchObject({
      notes: ['この期間は、上の＊の理由で差を表示できません。'],
      known: 0,
    });
    const gap: Change = (date) => (date > '2026-11-20' ? NONE_KNOWN : {});
    expect(compared(() => ({}), false, gap).notes).toEqual([
      'この月は、終わりのほうの測定が途切れています。',
    ]);
  });

  it('is only the amount of which a part is missing, and its share', () => {
    const { notes, rows } = compared((date) => (date > '2026-09-10' ? { sold_wh: null } : {}));
    expect(notes).toEqual(['前月の売電は、一部の値が欠けています。']);
    const unknown = rows.filter(({ difference }) => difference === NONE).map(({ name }) => name);
    expect(unknown).toEqual(['売電', '自家消費率']);
    // Each of them leads to the note.
    expect(rows.filter(({ isNoted }) => isNoted).map(({ name }) => name)).toEqual(unknown);
    // The share would be of only a part. What there is of the amount stays.
    expect(rows.find(({ name }) => name === '自家消費率')?.there).toBe(NONE);
    expect(rows.find(({ name }) => name === '売電')?.there).toBe('5.0');
  });

  it('does not mind what is too short to matter', () => {
    const start = Date.parse(energyOf(SEPTEMBER[0]).start);
    const known = (time: number) =>
      compared(on('01', { gap_from: new Date(start - time).toISOString() })).known;
    // 1 % of 30 days are 7.2 hours.
    expect([known(0.3 * DAY), known(0.3 * DAY + MINUTE)]).toEqual([8, 0]);
  });

  it('does not mind up to 3 minutes in a time of a few hours', () => {
    const known = (minutes: number) => {
      const hours = (date: string, gap: number) => {
        const start = Date.parse(energyOf(date).start);
        const gap_from = new Date(start - gap * MINUTE).toISOString();
        return sideOf(
          hoursOf(date, 2, (hour) => (hour === 0 ? { gap_from } : {})),
          false,
        );
      };
      const sides = { here: hours('2026-12-24', 0), there: hours('2026-12-23', minutes) };
      return compareSides(sides, NAMES).notes.length;
    };
    expect([known(3), known(4)]).toEqual([0, 1]);
  });
});

it('names both periods as short as they are clear', () => {
  const names = (kind: Kind, date: string, compare: Compare) => {
    const period = periodOf(kind, date);
    const other = otherOf(period, compare);
    if (!other) return null;
    return [...columnNames(period, other, compare), paleName(other, period, compare)];
  };
  expect(names('day', '2026-12-24', 'previous')).toEqual(['24日', '23日', '前日（12月23日）']);
  expect(names('day', '2026-01-01', 'previous')?.[2]).toBe('前日（2025年12月31日）');
  expect(names('week', '2026-12-24', 'previous')).toEqual([
    ...['この週', '前週', '前週（12月14日の週）'],
  ]);
  expect(names('week', '2026-12-24', 'year')).toEqual([
    ...['この週', '前年', '前年（2025年12月22日の週）'],
  ]);
  // Both begin in the same year.
  expect(names('week', '2025-01-01', 'year')?.[2]).toBe('前年（2024年1月1日の週）');
  expect(names('month', '2026-01-05', 'previous')).toEqual(['1月', '12月', '前月（2025年12月）']);
  expect(names('month', '2026-12-05', 'year')).toEqual(['2026年', '2025年', '前年（2025年12月）']);
  expect(names('year', '2026-12-05', 'previous')).toEqual(['2026年', '2025年', '前年（2025年）']);
  expect([yearText('2025-12-31', '2026-01-01'), yearText('2026-01-01', '2026-12-31')]).toEqual([
    ...['2025年', ''],
  ]);
});

it('names a period that was chosen by its date, with the year only if that is another one', () => {
  const names = (kind: Kind, date: string, compare: Compare) => {
    const period = periodOf(kind, date);
    const other = otherOf(period, compare);
    if (!other) return null;
    return [
      chosenName(other, period),
      ...[nameOf(other, period, compare), paleName(other, period, compare)],
      ...[labelOf(other, period, compare), otherTitle(other, period, compare)],
      columnNames(period, other, compare).join(),
    ];
  };
  const same = (name: string) => [name, name, `比較（${name}）`, '比較'];
  expect(names('day', '2026-12-24', '2026-12-03')).toEqual([
    ...same('12月3日'),
    ...['12月3日（木）', '24日,3日'],
  ]);
  expect(names('day', '2026-11-03', '2026-12-03')?.at(-1)).toBe('11月3日,12月3日');
  expect(names('day', '2025-12-24', '2026-12-03')).toEqual([
    ...same('2026年12月3日'),
    ...['2026年12月3日（木）', '2025年12月24日,2026年12月3日'],
  ]);
  expect(names('week', '2026-12-24', '2026-12-03')).toEqual([
    ...same('11月30日の週'),
    ...['11月30日（月）～12月6日（日）', 'この週,11月30日の週'],
  ]);
  expect(names('month', '2026-02-24', '2026-12-03')).toEqual([
    ...same('12月'),
    ...['12月', '2月,12月'],
  ]);
  expect(names('month', '2025-02-24', '2026-12-03')).toEqual([
    ...same('2026年12月'),
    ...['2026年12月', '2025年2月,2026年12月'],
  ]);
  expect(names('year', '2022-02-24', '2026-12-03')).toEqual([
    ...same('2026年'),
    ...['2026年', '2022年,2026年'],
  ]);
  const longest = (['day', 'week', 'month', 'year'] as Kind[]).map(longestNameOf);
  expect(longest).toEqual(['2026年12月28日', '2026年12月28日の週', '2026年12月', '2026年']);
});

it('begins the choice of another period with what is compared, on the same day of it', () => {
  const limits = { first: '2022-01-10', today: '2026-12-24' };
  const start = (kind: Kind, date: string, compare: Compare) => {
    const period = periodOf(kind, date);
    return dayIn(otherOf(period, compare) ?? period, period, compare, limits);
  };
  expect(start('day', '2026-12-24', 'previous')).toBe('2026-12-23');
  expect(start('week', '2026-12-24', 'year')).toBe('2025-12-25');
  expect(start('month', '2026-03-31', 'previous')).toBe('2026-02-28');
  expect(start('year', '2022-12-24', 'year')).toBe('2022-01-10');
  expect(start('month', '2026-03-31', '2026-10-05')).toBe('2026-10-05');
  expect(start('month', '2026-03-31', '2021-10-05')).toBe('2022-01-10');
});

it('writes the year of the other period where it is not clear', () => {
  const title = (kind: Kind, date: string, compare: Compare) => {
    const period = periodOf(kind, date);
    const other = otherOf(period, compare);
    return other && otherTitle(other, period, compare);
  };
  expect(title('month', '2026-12-05', 'previous')).toBe('11月');
  expect(title('month', '2026-01-05', 'previous')).toBe('2025年12月');
  expect(title('month', '2026-12-05', 'year')).toBe('2025年12月');
  expect(title('day', '2026-12-05', 'previous')).toBe('12月4日（金）');
  expect(title('week', '2025-01-01', 'year')).toBe('2024年1月1日（月）～1月7日（日）');
  expect(title('year', '2026-12-05', 'previous')).toBe('2025年');
});
