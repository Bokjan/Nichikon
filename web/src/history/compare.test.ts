import { describe, expect, it } from 'vitest';
import type { EnergyItem } from '../api/client';
import { NONE } from '../format';
import { energyOf, summaryOf } from '../test/server';
import {
  type Compare,
  columnNames,
  commonDays,
  compareSearch,
  compareSides,
  offered,
  otherOf,
  paleName,
  partText,
  readCompare,
  sameHours,
  sideOf,
  sideOfHours,
  yearText,
} from './compare';
import { type Kind, periodOf } from './period';

const HOUR = 3_600_000;
const TOKYO = 'Asia/Tokyo';

describe('the choice', () => {
  it('is in the address, and what means nothing there is none', () => {
    expect(['?compare=previous', '?a=1&compare=year', '?compare=all', ''].map(readCompare)).toEqual(
      ['previous', 'year', null, null],
    );
    expect([compareSearch('year'), compareSearch(null)]).toEqual(['?compare=year', '']);
  });

  it('stays the same for each kind of period as far as it has one', () => {
    const values = (['day', 'week', 'month', 'year', 'all'] as Kind[]).map((kind) =>
      [offered(kind, 'previous')?.value, offered(kind, 'year')?.value].join(),
    );
    // The year before a year is both.
    expect(values).toEqual(['previous,year', 'previous,year', 'previous,year', 'year,year', ',']);
    expect(offered('day', null)).toBeNull();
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
    const parts = other && commonDays(period, other, today);
    if (!parts) return null;
    const { here, there, isWhole } = parts;
    return `${here.from} ${here.to} / ${there.from} ${there.to}${isWhole ? ' whole' : ''}`;
  };

  it('is all of both if they are over', () => {
    expect(common('month', '2026-11-05', '2026-12-01')).toBe(
      '2026-11-01 2026-12-01 / 2026-10-01 2026-11-01 whole',
    );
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
      const parts = other && commonDays(period, other, today);
      return parts && partText(kind, parts);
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
      return same && [same.here.length, same.there.length, same.until];
    };
    expect(hours('14:35')).toEqual([14, 14, '14時']);
    expect(hours('14:01')).toEqual([13, 13, '13時']);
    expect(hours('14:02')).toEqual([14, 14, '14時']);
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
    expect([same?.here.length, same?.there.length, same?.until]).toEqual([5, 6, '6時']);
  });

  it('are added up', () => {
    const side = sideOfHours(hoursOf('2026-12-24', 14));
    expect(side?.energy).toMatchObject({ pv_wh: 14_000, bought_wh: 21_000, samples: 840 });
    expect([side?.late, side?.missing]).toEqual([0, 0]);
    // Those before the day are known.
    expect(side?.energy.gap_from).toBeNull();
    expect(sideOfHours([])).toBeNull();
  });

  it('are not nothing where nothing is known', () => {
    const side = sideOfHours(hoursOf('2026-12-24', 2, () => ({ sold_wh: null })));
    expect([side?.energy.sold_wh, side?.energy.pv_wh]).toEqual([null, 2000]);
  });

  it('say how long the home had no readings at the start', () => {
    const none = Object.fromEntries(Object.keys(KNOWN).map((key) => [key, null]));
    const side = sideOfHours(
      hoursOf('2026-12-24', 10, (hour) => {
        if (hour < 3) return { ...none, has_data: false, samples: 0, gap_from: null };
        return hour === 3 ? { gap_from: null, samples: 45 } : {};
      }),
    );
    expect((side?.late ?? 0) / HOUR).toBe(3.25);
  });

  it('keep a gap that began before the day', () => {
    const gap = '2026-12-23T10:00:00.000Z';
    const side = sideOfHours(hoursOf('2026-12-24', 5, (hour) => (hour ? {} : { gap_from: gap })));
    expect(side?.energy.gap_from).toBe(gap);
  });
});

const DAY = 24 * HOUR;
/** The totals of some days, of which nothing is missing. */
const side = (from: string, to: string, change: Partial<EnergyItem> = {}, expected?: number) => {
  const { start, end } = energyOf(from, {}, 9, to);
  const samples = (Date.parse(end) - Date.parse(start)) / 60_000;
  const energy = { ...KNOWN, samples, gap_from: start, energy_until: end, ...change };
  return sideOf(
    summaryOf(energyOf(from, energy, 9, to), { expected_samples: expected ?? samples }),
  );
};
const NAMES = { here: 'この月', there: '前月' };
const NOVEMBER = ['2026-11-01', '2026-12-01'] as const;
const OCTOBER = ['2026-10-01', '2026-11-01'] as const;
const SEPTEMBER = ['2026-09-01', '2026-10-01'] as const;

describe('what differs', () => {
  const row = (here: Partial<EnergyItem>, there: Partial<EnergyItem>, name = '発電') => {
    const { rows } = compareSides(side(...NOVEMBER, here), side(...SEPTEMBER, there), NAMES);
    const { difference, percent, words } = rows.find((row) => row.name === name) ?? {};
    return [difference, percent, words];
  };

  it('has a sign, a percentage and words', () => {
    expect(row({ pv_wh: 12_000 }, { pv_wh: 10_000 })).toEqual(['+2.0', '+20 %', '2.0 kWh多い']);
    expect(row({ pv_wh: 8000 }, { pv_wh: 10_000 })).toEqual(['−2.0', '−20 %', '2.0 kWh少ない']);
    expect(row({ pv_wh: 0 }, { pv_wh: 10_000 })).toEqual(['−10.0', '−100 %', '10.0 kWh少ない']);
    expect(row({ pv_wh: 10_000 }, { pv_wh: 10_020 })).toEqual(['±0.0', null, '同じ']);
  });

  it('is that of the values that are shown', () => {
    // 1.04 and 0.96 would differ by 0.1, but both are written as 1.0.
    expect(row({ pv_wh: 1040 }, { pv_wh: 960 })[0]).toBe('±0.0');
    expect(row({ pv_wh: 1060 }, { pv_wh: 1040 })[0]).toBe('+0.1');
  });

  it('has no percentage of nearly nothing, and none that is too high to mean anything', () => {
    expect(row({ pv_wh: 1000 }, { pv_wh: 0 })).toEqual(['+1.0', null, '1.0 kWh多い']);
    expect(row({ pv_wh: 1500 }, { pv_wh: 999 })[1]).toBeNull();
    expect(row({ pv_wh: 1500 }, { pv_wh: 1000 })[1]).toBe('+50 %');
    expect(row({ pv_wh: 3000 }, { pv_wh: 1000 })[1]).toBe('+200 %');
    expect(row({ pv_wh: 3100 }, { pv_wh: 1000 })[1]).toBeNull();
  });

  it('is unknown if one of them is', () => {
    expect(row({ pv_wh: null }, {})).toEqual([NONE, null, '差は示せません']);
    expect(row({}, { pv_wh: null })[0]).toBe(NONE);
  });

  it('is in points for the shares', () => {
    const [here, there] = [
      { house_wh: 10_000, bought_wh: 3000 },
      { house_wh: 10_000, bought_wh: 5000 },
    ];
    expect(row(here, there, '自給率')).toEqual(['+20 pt', null, '20 ポイント高い']);
    expect(row(there, here, '自給率')).toEqual(['−20 pt', null, '20 ポイント低い']);
    expect(row({ pv_wh: 0 }, {}, '自家消費率')[0]).toBe(NONE);
  });
});

describe('what cannot be compared', () => {
  const compared = (here: ReturnType<typeof side>, there: ReturnType<typeof side>) => {
    const { rows, notes } = compareSides(here, there, NAMES);
    return { notes, differences: new Set(rows.map(({ difference }) => difference)) };
  };
  const whole = side(...SEPTEMBER);

  it('says nothing if nothing is missing', () => {
    expect(compared(side(...NOVEMBER), whole).notes).toEqual([]);
  });

  it('is said of different lengths, without a percentage', () => {
    const { rows, notes } = compareSides(
      side(...OCTOBER, { pv_wh: 2000 }),
      side(...NOVEMBER),
      NAMES,
    );
    expect(notes).toEqual(['長さが違います（31日と30日）。差にはその分も含みます。']);
    expect([rows[0]?.difference, rows[0]?.percent]).toEqual(['+1.0', null]);
  });

  it('does not mind the day that a leap year has more', () => {
    const { rows, notes } = compareSides(
      side('2024-01-01', '2025-01-01', { pv_wh: 2000 }),
      side('2023-01-01', '2024-01-01'),
      NAMES,
    );
    expect([notes.length, rows[0]?.percent]).toEqual([0, '+100 %']);
  });

  it.each([
    [
      'no value',
      { ...Object.fromEntries(Object.keys(KNOWN).map((key) => [key, null])), has_data: false },
      undefined,
      '前月の測定値はありません。',
    ],
    [
      'the energy of a gap before it',
      { gap_from: '2026-08-30T00:00:00Z' },
      undefined,
      '前月の値には、前から測定が途切れていた間の分も入っています。',
    ],
    ['a later beginning', { gap_from: null }, 40_000, '前月は、途中から測定を始めました。'],
    [
      'no end',
      { energy_until: '2026-09-29T00:00:00Z' },
      undefined,
      '前月は、終わりの測定が途切れています。',
    ],
    [
      'a gap until another device came',
      { device_replaced: true, samples: 40_000 },
      43_200,
      '前月は、機器の交換で測定が途切れた間の分を含みません。',
    ],
  ])('has no difference: %s', (_, change, expected, text) => {
    const { notes, differences } = compared(
      side(...NOVEMBER),
      side(...SEPTEMBER, change as Partial<EnergyItem>, expected),
    );
    expect(notes.slice(0, 2)).toEqual([text, 'このため、差は示しません。']);
    expect([...differences]).toEqual([NONE]);
  });

  it('does not mind what is too short to matter', () => {
    const start = Date.parse(energyOf(SEPTEMBER[0]).start);
    const before = (time: number) => ({ gap_from: new Date(start - time).toISOString() });
    // 1 % of 30 days are 7.2 hours.
    const notes = (time: number) =>
      compared(side(...NOVEMBER), side(...SEPTEMBER, before(time))).notes.length;
    expect([notes(0.3 * DAY - 1), notes(0.3 * DAY + 60_000)]).toEqual([0, 2]);
  });

  it('is said of the other device even if there is a difference', () => {
    const { notes, differences } = compared(
      side(...NOVEMBER),
      side(...SEPTEMBER, { device_replaced: true }),
    );
    expect(notes).toEqual([expect.stringMatching(/^前月：機器を交換したため/)]);
    expect(differences.has(NONE)).toBe(false);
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
    ...['この週', '前週', '前週（12月14日～）'],
  ]);
  expect(names('week', '2026-12-24', 'year')?.[2]).toBe('前年（2025年12月22日～）');
  expect(names('month', '2026-01-05', 'previous')).toEqual(['1月', '12月', '前月（2025年12月）']);
  expect(names('month', '2026-12-05', 'year')).toEqual(['2026年', '2025年', '前年（2025年12月）']);
  expect(names('year', '2026-12-05', 'previous')).toEqual(['2026年', '2025年', '前年（2025年）']);
  expect([yearText('2025-12-31', '2026-01-01'), yearText('2026-01-01', '2026-12-31')]).toEqual([
    ...['2025年', ''],
  ]);
});
