import { describe, expect, it } from 'vitest';
import type { EnergyItem, Periods } from '../../api/client';
import { addDays } from '../../format';
import { energyOf, summaryOf } from '../../test/server';
import { eventsOf, missingIn, unusualIn } from '../events';
import { type Period, periodOf } from '../period';
import { type Row, rowsOf } from '../rows';
import {
  absentText,
  beginningOf,
  columnsOf,
  conclusionOf,
  extremeShare,
  highestAmount,
  isKnown,
  isMostlyOwn,
  leftOutText,
  measuredText,
  tooFewText,
  wholeOf,
  yearAgoName,
} from './statements';

const TOKYO = 'Asia/Tokyo';
const FIRST = '2021-12-25';
const NOVEMBER = periodOf('month', '2026-11-01');
const YEAR_AGO = periodOf('month', '2025-11-01');
const LATER = Date.parse('2026-12-24T03:00:00Z');
const DAY_MINUTES = 1440;

const KNOWN: Partial<EnergyItem> = {
  ...{ pv_wh: 10_000, house_wh: 8000, bought_wh: 2000, sold_wh: 1000 },
  ...{ charged_wh: 3000, discharged_wh: 2700, has_data: true, samples: DAY_MINUTES },
  health_last: 95,
};

type Change = (date: string) => Partial<EnergyItem> | null;

/** Days of which everything is known, except for what is changed. `null` for a day without readings. */
function daysOf({ from, to }: Pick<Period, 'from' | 'to'>, change: Change = () => ({})) {
  const days: EnergyItem[] = [];
  for (let date = from; date < to; date = addDays(date, 1)) {
    const changed = change(date);
    const day = energyOf(date, changed === null ? {} : { ...KNOWN, ...changed });
    const energy_until = changed === null ? null : (changed.energy_until ?? day.end);
    days.push({ ...day, energy_until });
  }
  return days;
}

const rowsIn = (period: Period, items: readonly EnergyItem[], first = FIRST) =>
  rowsOf(period, items, LATER, first, TOKYO);

interface Setting {
  days?: Change;
  /** `null` if there is nothing a year ago. */
  ago?: Change | null;
  first?: string;
  period?: Period;
}

function conclude({ days, ago = null, first = FIRST, period = NOVEMBER }: Setting) {
  const whole = wholeOf(daysOf(period, days), period, first);
  if (!whole) throw new Error('without days');
  const yearAgo = ago && wholeOf(daysOf(YEAR_AGO, ago), YEAR_AGO, first);
  const beginning = beginningOf(whole, period, first);
  const found = conclusionOf({ period, energy: whole.energy, whole, yearAgo, beginning });
  return [`${found.start}${found.number ?? ''}${found.end}`, ...found.details];
}

describe('the conclusion', () => {
  it('says which part was not bought, and that of a year ago', () => {
    expect(conclude({ ago: () => ({ bought_wh: 1000 }) })).toEqual([
      '使った電気の75%を、買わずにまかないました。',
      '消費240.0 kWhに対し、買電は60.0 kWhでした。',
      '前年の11月の自給率は88%でした。',
    ]);
    expect(conclude({})).toHaveLength(2);
    expect(yearAgoName(periodOf('year', '2026-01-01'))).toBe('前年');
  });

  it('does not round to nothing or to all', () => {
    expect(conclude({ days: () => ({ bought_wh: 7990 }) })[0]).toBe(
      '買わずにまかなえたのは、使った電気の1%未満でした。',
    );
    expect(conclude({ days: () => ({ bought_wh: 10 }) })[0]).toBe(
      '使った電気の99%以上を、買わずにまかないました。',
    );
  });

  it('has the same share as the days and months, also of a year ago', () => {
    const change: Change = () => ({ bought_wh: 32 });
    expect(conclude({ days: change, ago: change })).toEqual([
      '使った電気の99%以上を、買わずにまかないました。',
      '消費240.0 kWhに対し、買電は1.0 kWhでした。',
      '前年の11月の自給率は99%以上でした。',
    ]);
  });

  it('has another sentence if nothing was bought, or all', () => {
    expect(conclude({ days: () => ({ bought_wh: 0 }) })).toEqual([
      '使った電気のすべてを、買わずにまかないました。',
      '消費は240.0 kWhで、買電はありませんでした。',
    ]);
    expect(conclude({ days: () => ({ bought_wh: 8000 }) })).toEqual([
      '買った電気の量は、使った量と同じでした。',
      '消費240.0 kWhに対し、買電は240.0 kWhでした。',
    ]);
    expect(conclude({ days: () => ({ bought_wh: 9000 }) })).toEqual([
      '買った電気の量が、使った量を上回りました。',
      '消費240.0 kWhに対し、買電は270.0 kWhでした。',
      '買電には、蓄電池への充電などに使った分も含まれています。',
    ]);
  });

  it('has another sentence if nothing was used', () => {
    expect(conclude({ days: () => ({ house_wh: 0, bought_wh: 0 }) })).toEqual([
      '消費はありませんでした。',
      '買電もありませんでした。',
    ]);
    expect(conclude({ days: () => ({ house_wh: 0 }) })[1]).toBe('買電は60.0 kWhでした。');
  });

  it('says so if it is not known', () => {
    const UNKNOWN = '自給率は分かりません。';
    expect(conclude({ days: () => ({ bought_wh: null }) })).toEqual([
      UNKNOWN,
      '消費か買電の値がないため、計算できません。',
    ]);
    // The other amounts of the same days are known.
    expect(conclude({ days: (date) => (date < '2026-11-10' ? { house_wh: null } : {}) })).toEqual([
      UNKNOWN,
      '消費か買電の一部が分からないため、計算できません。',
    ]);
  });

  it('says from when on it is, and compares nothing with that', () => {
    const first = '2026-11-24';
    const days: Change = (date) => (date < first ? null : {});
    expect(conclude({ days, first, ago: () => ({}) })).toEqual([
      '使った電気の75%を、買わずにまかないました。',
      '11月24日（火）からの消費56.0 kWhに対し、買電は14.0 kWhでした。',
    ]);
  });

  it('says so if there is something else than the late beginning', () => {
    const first = '2026-11-10';
    const days: Change = (date) =>
      date < first ? null : date === '2026-11-20' ? { device_replaced: true, samples: 600 } : {};
    expect(conclude({ days, first })[2]).toBe(
      '電力量は実際と異なることがあります。理由は、下の「電力量」の＊に書いてあります。',
    );
  });

  it('is from the whole month if the first record was at its start', () => {
    expect(conclude({ first: '2026-11-01' })[1]).toBe(
      '消費240.0 kWhに対し、買電は60.0 kWhでした。',
    );
  });

  it('is not compared, and says why, if a counter started again', () => {
    const days: Change = (date) =>
      date === '2026-11-27' ? { resets: 1, gap_from: '2026-11-26T03:00:00Z' } : {};
    expect(conclude({ days, ago: () => ({}) }).slice(2)).toEqual([
      '電力量は実際と異なることがあります。理由は、下の「電力量」の＊に書いてあります。',
    ]);
  });

  it('is not beside a year ago of which a part is missing', () => {
    const ago: Change = (date) => (date > '2025-11-20' ? null : {});
    expect(conclude({ ago })).toHaveLength(2);
  });
});

describe('the columns of other times', () => {
  const columns = (days: Change, ago: Change, first = FIRST) => {
    const whole = wholeOf(daysOf(NOVEMBER, days), NOVEMBER, first);
    if (!whole) throw new Error('without days');
    const side = wholeOf(daysOf(YEAR_AGO, ago), YEAR_AGO, first);
    return columnsOf({ self: 'この月', whole }, [{ period: YEAR_AGO, name: '前年の11月', side }]);
  };

  it('have the amounts, of days without a gap or with one in the middle', () => {
    const all = ['300.0', '240.0', '60.0', '30.0', '90.0', '81.0'];
    const { columns: found, notes } = columns(
      () => ({}),
      () => ({}),
    );
    expect(found.map(({ values }) => [...values].sort())).toEqual([[...all].sort()]);
    expect(notes).toEqual([]);
  });

  it('are not there without data', () => {
    expect(
      columns(
        () => ({}),
        () => null,
      ),
    ).toEqual({ columns: [], notes: [] });
  });

  it('have no amounts if those of the other time are not all, and say why', () => {
    const { columns: found, notes } = columns(
      () => ({}),
      (date) => (date > '2025-11-20' ? null : {}),
    );
    expect(new Set(found[0]?.values)).toEqual(new Set(['－※']));
    expect(notes.join()).toContain('前年の11月');
  });

  it('have no amounts if the month itself began later', () => {
    const { columns: found, notes } = columns(
      (date) => (date < '2026-11-24' ? null : {}),
      () => ({}),
      '2026-11-24',
    );
    expect(new Set(found[0]?.values)).toEqual(new Set(['－※']));
    expect(notes).toEqual(['この月の値は、上の＊の理由でほかの月と比べられません。']);
  });
});

describe('records', () => {
  const rows = (change: Change, first = FIRST) => rowsIn(NOVEMBER, daysOf(NOVEMBER, change), first);
  const dates = (some: readonly Row[] | undefined) => some?.map(({ date }) => date);

  it('are only from days of which everything is known', () => {
    const all = rows((date) => {
      if (date === '2026-11-03') return { pv_wh: 90_000, gap_from: '2026-11-01T00:00:00Z' };
      if (date === '2026-11-04') return { pv_wh: 80_000, resets: 1 };
      if (date === '2026-11-05') return { pv_wh: 70_000, device_replaced: true };
      if (date === '2026-11-06') return null;
      return date === '2026-11-09' ? { pv_wh: 20_000 } : {};
    });
    const known = all.filter(isKnown);
    expect(known).toHaveLength(26);
    const highest = highestAmount(known, (item) => item.pv_wh);
    expect(highest?.text).toBe('20.0 kWh');
    expect(dates(highest?.rows)).toEqual(['2026-11-09']);
    expect(leftOutText(all, 'day')).toBe('電力量が正確に分からない日は除いています（4日分）。');
  });

  it('are of all days that show the same', () => {
    const highest = highestAmount(
      rows((date) => ({ pv_wh: { '2026-11-02': 20_010, '2026-11-08': 20_040 }[date] ?? 5000 })),
      (item) => item.pv_wh,
    );
    expect(dates(highest?.rows)).toEqual(['2026-11-02', '2026-11-08']);
    expect(
      highestAmount(
        rows(() => ({ pv_wh: 20 })),
        (item) => item.pv_wh,
      ),
    ).toBeNull();
  });

  it('do not take nearly all of a share for all of it, unless nothing was bought as it is shown', () => {
    const best = (bought_wh: number) =>
      extremeShare(
        rows(() => ({ bought_wh })),
        1,
      )?.text;
    expect([best(60), best(40)]).toEqual([...['99%以上', '100%']]);
  });

  it('do not count what was before the first record as left out', () => {
    const all = rows((date) => (date < '2026-11-20' ? null : {}), '2026-11-20');
    expect(leftOutText(all, 'day')).toBeNull();
  });

  it('need some days or months', () => {
    expect([tooFewText(4, 'day'), tooFewText(5, 'day')]).toEqual([
      '電力量が正確に分かる日が5日に満たないため、表示できません。',
      null,
    ]);
    expect([tooFewText(2, 'month'), tooFewText(3, 'month')]).toEqual([
      '電力量が正確に分かる月が3か月に満たないため、表示できません。',
      null,
    ]);
  });

  it('know the best and the worst share, and the days from 90% on', () => {
    const shares: Record<string, number> = {
      '2026-11-02': 836,
      '2026-11-03': 844,
      '2026-11-04': 0,
    };
    const all = rows((date) => ({ bought_wh: shares[date] ?? 4000 }));
    expect(extremeShare(all, 1)).toMatchObject({ text: '100%' });
    expect(extremeShare(all, -1)).toMatchObject({ text: '50%' });
    // 89.55 and 89.45: as they are shown.
    expect(dates(all.filter(isMostlyOwn))).toEqual(['2026-11-02', '2026-11-04']);
  });
});

describe('what did not happen', () => {
  const absent = (change: Change, periods: Periods['periods'] = [], first = FIRST) => {
    const days = daysOf(NOVEMBER, change);
    const whole = wholeOf(days, NOVEMBER, first);
    if (!whole) throw new Error('without days');
    const rows = rowsIn(NOVEMBER, days, first);
    const all = unusualIn(eventsOf({ periods }, LATER), rows);
    const energy = energyOf(NOVEMBER.from, whole.energy);
    const summary = summaryOf(energy, { expected_samples: 30 * DAY_MINUTES });
    return absentText(all, summary, beginningOf(whole, NOVEMBER, first) !== null);
  };

  it('is said if everything was measured', () => {
    expect(absent(() => ({}))).toBe('異常も出力抑制もありませんでした。');
    expect(absent(() => ({ faulty: 3 }))).toBe('出力抑制はありませんでした。');
    expect(absent(() => ({ faulty: 3, restrained: 1 }))).toBeNull();
  });

  it('is only about what was measured if anything is missing', () => {
    const text = '測定できた範囲では、異常も出力抑制もありませんでした。';
    expect(absent((date) => (date === '2026-11-05' ? null : {}))).toBe(text);
    expect(absent((date) => (date < '2026-11-24' ? null : {}), [], '2026-11-24')).toBe(text);
    // Nothing is missing if the first record was at the very beginning.
    expect(absent(() => ({}), [], '2026-11-01')).toBe('異常も出力抑制もありませんでした。');
  });

  it('is not said about the grid, of which nobody knows for how long the device said nothing', () => {
    // Its state of health is known, but that is another property.
    expect(absent(() => ({ islanded: 0, health_last: 95 }))).not.toContain('自立運転');
  });
});

describe('missing readings', () => {
  const summary = (samples: number) =>
    summaryOf(energyOf('2026-11-01', { samples }), { expected_samples: 43_200 });

  const missing = (...times: [start: string, end: string][]) => {
    const periods = times.map(([start, end]) => ({
      ...{ kind: 'missing', mode: null, code: null, start, end },
    })) as Periods['periods'];
    const found = missingIn(eventsOf({ periods }, LATER));
    const rows = rowsIn(
      NOVEMBER,
      // Two minutes are missing on each day, of which the server does not speak.
      daysOf(NOVEMBER, () => ({ samples: 1438 })),
    );
    return found && [found.minutes, rows.filter(found.isMeant).map(({ date }) => date)];
  };

  it('are those times that the server lists, and not all of single minutes', () => {
    expect(missing()).toBeNull();
    expect(missing(['2026-11-19T20:00:00Z', '2026-11-19T23:20:00Z'])).toEqual([
      ...[200, ['2026-11-20']],
    ]);
  });

  it('are on each day that they touch', () => {
    expect(
      missing(
        ['2026-11-04T14:00:00Z', '2026-11-04T16:00:00Z'],
        ['2026-11-09T14:00:00Z', '2026-11-09T15:00:00Z'],
      ),
    ).toEqual([180, ['2026-11-04', '2026-11-05', '2026-11-09']]);
  });

  it('are left over from the part that was measured', () => {
    expect(measuredText(summary(38_000), 'この月', null)).toBe(
      '測定できた時間は、この月の88%です。',
    );
    expect(measuredText(summary(43_199), 'この月', null)).toBe(
      '測定できた時間は、この月の99%以上です。',
    );
    expect(measuredText(summary(43_200), 'この月', '11月24日（火）')).toBe(
      '測定できた時間は、測定を始めた11月24日（火）以降の100%です。',
    );
    expect(measuredText(summaryOf(energyOf('2026-11-01')), 'この月', null)).toBeNull();
  });
});
