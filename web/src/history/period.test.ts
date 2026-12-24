import { describe, expect, it } from 'vitest';
import { addDays } from '../format';
import {
  addressOf,
  chosenIn,
  dateOf,
  isDate,
  isSame,
  KINDS,
  type Kind,
  longestTitleOf,
  moved,
  periodOf,
  readChoice,
  titleOf,
} from './period';

const LIMITS = { first: '2021-12-25', today: '2026-12-24' };

describe('a week', () => {
  it('goes from Monday to Sunday', () => {
    for (const date of ['2026-12-21', '2026-12-24', '2026-12-27']) {
      expect(periodOf('week', date)).toMatchObject({ date, from: '2026-12-21', to: '2026-12-28' });
    }
    expect(periodOf('week', '2026-12-28').from).toBe('2026-12-28');
    expect(periodOf('week', '2024-03-01')).toMatchObject({ from: '2024-02-26', to: '2024-03-04' });
  });

  it('has both years in its title if there are two', () => {
    const title = (date: string) => titleOf(periodOf('week', date));
    expect(title('2026-12-24')).toBe('2026年12月21日（月）～12月27日（日）');
    expect(title('2026-01-01')).toBe('2025年12月29日（月）～2026年1月4日（日）');
  });
});

describe('a month', () => {
  it('has as many days as it has', () => {
    for (const [date, from, to, days] of [
      ['2026-02-10', '2026-02-01', '2026-03-01', 28],
      ['2024-02-29', '2024-02-01', '2024-03-01', 29],
      ['2026-04-30', '2026-04-01', '2026-05-01', 30],
      ['2026-12-01', '2026-12-01', '2027-01-01', 31],
    ] as const) {
      const period = periodOf('month', date);
      expect(period).toMatchObject({ date, from, to });
      expect(dateOf(period, days)).toBe(to);
    }
    expect(titleOf(periodOf('month', '2026-02-10'))).toBe('2026年2月');
  });
});

describe('a year', () => {
  it('has twelve months, and is a leap year or not', () => {
    const period = periodOf('year', '2024-02-29');
    expect(period).toMatchObject({ from: '2024-01-01', to: '2025-01-01' });
    expect([dateOf(period, 0), dateOf(period, 2), dateOf(period, 11)]).toEqual([
      '2024-01-01',
      '2024-03-01',
      '2024-12-01',
    ]);
    expect(titleOf(period)).toBe('2024年');
  });
});

describe('all of the time', () => {
  it('is the same whichever day is chosen, and within what the server answers', () => {
    const period = periodOf('all', '2026-12-24');
    expect(period).toMatchObject({ date: '2026-12-24', from: '2000-01-01', to: '2100-01-01' });
    expect(isSame(period, periodOf('all', '2022-01-01'))).toBe(true);
    expect(dateOf(period, 26)).toBe('2026-01-01');
    // The next one begins for nobody.
    expect(moved(period, 1, LIMITS) ?? moved(period, -1, { ...LIMITS, first: null })).toBeNull();
  });

  it('says since when it is, once that is known', () => {
    expect(titleOf(periodOf('all', '2026-12-24'))).toBe('全期間');
    expect(titleOf(periodOf('all', '2026-12-24'), '2021-12-25')).toBe('2021年12月25日（土）～今日');
  });
});

describe('the longest title', () => {
  // The digits all have the same width, which is about half of that of the others.
  const width = (text: string) => text.length + text.replace(/\d/g, '').length;

  it.each(Object.keys(KINDS) as Kind[])('has room for all others: %s', (kind) => {
    let longest = 0;
    for (let date = '2020-01-01'; date < '2032-01-01'; date = addDays(date, 1)) {
      longest = Math.max(longest, width(titleOf(periodOf(kind, date), date)));
    }
    expect(width(longestTitleOf(kind))).toBe(longest);
  });
});

describe('moving', () => {
  const move = (kind: Kind, date: string, count: 1 | -1, limits = LIMITS) =>
    moved(periodOf(kind, date), count, limits);

  it('keeps the day of the week, and stays within the limits', () => {
    expect(move('day', '2026-01-01', -1)).toBe('2025-12-31');
    expect(move('week', '2026-12-10', 1)).toBe('2026-12-17');
    // The present week, but not a day that has not come yet.
    expect(move('week', '2026-12-18', 1)).toBe('2026-12-24');
    // The first week began on a Saturday.
    expect(move('week', '2021-12-28', -1)).toBe('2021-12-25');
  });

  it('keeps the day of the month, or takes its last one', () => {
    expect(move('month', '2026-03-31', -1)).toBe('2026-02-28');
    expect(move('month', '2026-01-15', -1)).toBe('2025-12-15');
    expect(move('year', '2024-02-29', 1)).toBe('2025-02-28');
    // The first month and year, and the present ones.
    expect(move('month', '2022-01-10', -1)).toBe('2021-12-25');
    expect(move('month', '2026-11-30', 1)).toBe('2026-12-24');
    expect(move('year', '2022-05-05', -1)).toBe('2021-12-25');
    expect(move('month', '2021-12-25', -1)).toBeNull();
    expect(move('year', '2021-12-25', -1)).toBeNull();
    expect(move('month', '2026-12-01', 1)).toBeNull();
    expect(move('year', '2026-01-01', 1)).toBeNull();
  });

  it('is the same on the way to a month or a year that is chosen directly', () => {
    expect(chosenIn('month', '2024-02-01', '2026-12-31', LIMITS)).toBe('2024-02-29');
    expect(chosenIn('month', '2021-12-01', '2026-12-01', LIMITS)).toBe('2021-12-25');
    expect(chosenIn('month', '2026-12-01', '2026-11-30', LIMITS)).toBe('2026-12-24');
    // Only the year counts.
    expect(chosenIn('year', '2023-07-01', '2026-03-10', LIMITS)).toBe('2023-03-10');
  });

  it('is not possible beyond the limits', () => {
    expect(move('day', '2026-12-24', 1)).toBeNull();
    expect(move('week', '2026-12-21', 1)).toBeNull();
    expect(move('day', '2021-12-25', -1)).toBeNull();
    expect(move('week', '2021-12-26', -1)).toBeNull();
  });

  it('leads back from outside', () => {
    expect(move('day', '2027-05-05', -1)).toBe('2026-12-24');
    expect(move('day', '2019-05-05', 1)).toBe('2021-12-25');
  });

  it('has no first day as long as that is not known', () => {
    const limits = { today: '2026-12-24', first: null };
    expect(moved(periodOf('day', '2021-12-25'), -1, limits)).toBe('2021-12-24');
  });
});

describe('the address', () => {
  it('is read as it is written', () => {
    for (const choice of [
      { kind: 'day', date: null },
      { kind: 'week', date: null },
      { kind: 'day', date: '2024-02-29' },
      { kind: 'week', date: '2026-12-24' },
      { kind: 'month', date: '2026-02-28' },
      { kind: 'year', date: null },
      { kind: 'all', date: '2026-12-24' },
    ] as const) {
      const [kind, date] = addressOf(7, choice).replace('/sites/7/history', '').split('/').slice(1);
      expect(readChoice(kind, date)).toEqual(choice);
    }
  });

  it('means nothing with something else', () => {
    expect(readChoice('toString', undefined)).toBeNull();
    expect(readChoice('day', '')).toBeNull();
    for (const text of ['2026-02-29', '2026-13-01', '2026-00-10', '26-01-01', '1999-12-31']) {
      expect(isDate(text), text).toBe(false);
    }
    // The server does not know dates that are later than this.
    expect(isDate('9999-12-31')).toBe(false);
  });
});
