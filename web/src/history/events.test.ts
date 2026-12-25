import { describe, expect, it } from 'vitest';
import type { EnergyItem, Periods } from '../api/client';
import { energyOf } from '../test/server';
import {
  durationText,
  eventsOf,
  notesOnBars,
  notesOnTime,
  onBarAxis,
  onTimeAxis,
  wordsAt,
  wordsOf,
} from './events';
import { periodOf } from './period';
import { rowsOf } from './rows';

type Event = Periods['periods'][number];

const TOKYO = 'Asia/Tokyo';
const time = (text: string) => Date.parse(`${text}:00+09:00`);
const event = (kind: Event['kind'], start: string, end: string, change: Partial<Event> = {}) => ({
  ...{ kind, mode: null, code: null, ...change },
  start: new Date(time(start)).toISOString(),
  end: new Date(time(end)).toISOString(),
});
const mode = (mode: Event['mode'], start: string, end: string) =>
  event('mode', start, end, { mode });
const DAY = periodOf('day', '2026-11-28');
const START = time('2026-11-28T00:00');
const FAULT = event('fault', '2026-11-28T06:55', '2026-11-28T08:50', { code: 101 });
const MODES = [
  mode('green', '2026-11-28T00:00', '2026-11-28T03:30'),
  mode('manual_charging', '2026-11-28T03:30', '2026-11-28T06:30'),
  mode('green', '2026-11-28T06:30', '2026-11-29T00:00'),
];
/** Long after them. */
const ASKED = time('2026-12-24T12:00');
const of = (...periods: Event[]) => eventsOf({ periods }, ASKED);

describe('modes', () => {
  it('are one if there is only a gap between them, and change where another one is found', () => {
    const { modes } = of(
      mode('green', '2026-11-28T00:00', '2026-11-28T03:00'),
      mode('green', '2026-11-28T05:00', '2026-11-28T08:00'),
      mode('selling', '2026-11-28T10:00', '2026-11-28T12:00'),
    );
    expect(modes).toEqual([
      { mode: 'green', start: START, end: time('2026-11-28T10:00') },
      { mode: 'selling', start: time('2026-11-28T10:00'), end: time('2026-11-28T12:00') },
    ]);
  });

  it('are not marked as long as they are as always', () => {
    const events = of(mode('green', '2026-11-28T00:00', '2026-11-29T00:00'));
    expect(onTimeAxis(events, START)).toEqual({ marks: [], lanes: [] });
    expect(wordsAt(events, { start: START, end: START + 60_000 })).toEqual([]);
    expect(notesOnTime(events, [], DAY, TOKYO)).toEqual([]);
  });

  it('are marked with their name, also if they last all day', () => {
    const events = of(mode('selling', '2026-11-28T00:00', '2026-11-29T00:00'));
    const { marks, lanes } = onTimeAxis(events, START);
    expect(marks).toEqual([]);
    expect(lanes).toEqual([
      { name: 'モード', items: [{ look: 'part', text: '売電', from: 0, to: 1440 }] },
    ]);
    expect(notesOnTime(events, [], DAY, TOKYO)).toEqual([
      'グリーンモード以外：売電モード 0:00～24:00',
    ]);
  });
});

describe('on a time axis', () => {
  const events = of(
    ...MODES,
    FAULT,
    event('restraint', '2026-11-28T11:00', '2026-11-28T12:30'),
    event('restraint', '2026-11-28T13:00', '2026-11-28T13:05'),
    event('missing', '2026-11-28T20:00', '2026-11-28T21:00'),
    event('islanded', '2026-11-28T18:20', '2026-11-28T19:55'),
  );

  it('have a place each', () => {
    const { marks, lanes } = onTimeAxis(events, START);
    expect(marks).toEqual([
      { look: 'missing', from: 1200, to: 1260 },
      // Only of the generation.
      { look: 'tint', isInFirst: true, from: 660, to: 750 },
      { look: 'tint', isInFirst: true, from: 780, to: 785 },
      { look: 'tint', from: 415, to: 530 },
      { look: 'tint', from: 1100, to: 1195 },
      { look: 'change', from: 210, to: 210 },
      { look: 'change', from: 390, to: 390 },
    ]);
    expect(lanes.map(({ name, items }) => [name, items.length])).toEqual([
      ['モード', 1],
      ['抑制', 2],
      ['異常', 1],
      ['自立', 1],
    ]);
  });

  it('are said at each step that they touch', () => {
    const words = (from: string, to: string) =>
      wordsAt(events, { start: time(`2026-11-28T${from}`), end: time(`2026-11-28T${to}`) });
    expect(words('03:29', '03:30')).toEqual(['モード：グリーンモード']);
    expect(words('03:15', '03:45')).toEqual(['モード：グリーンモード → 蓄電池充電']);
    expect(words('06:54', '06:55')).toEqual(['モード：グリーンモード']);
    expect(words('06:55', '06:56')).toEqual(['異常（コード 101）', 'モード：グリーンモード']);
    expect(words('08:50', '08:51')).toEqual(['モード：グリーンモード']);
    expect(words('12:29', '12:30')).toContain('出力抑制');
    expect(words('19:54', '19:55')).toContain('自立運転');
    expect(words('19:55', '19:56')).not.toContain('自立運転');
    // Beside the values, it is only called a mode if it does not say so itself.
    const shown = (from: string, to: string) =>
      wordsAt(events, { start: time(`2026-11-28T${from}`), end: time(`2026-11-28T${to}`) }, true);
    expect(shown('03:29', '03:30')).toEqual(['グリーンモード']);
    expect(shown('03:15', '03:45')).toEqual(['グリーンモード → 蓄電池充電']);
    expect(shown('03:45', '03:46')).toEqual(['モード：蓄電池充電']);
    expect(words('20:00', '20:15')).toContain('測定が途切れた時間');
  });

  it('are listed with their times and codes', () => {
    // A period has the minutes without a reading in it as well.
    const items = [{ restrained: 60 }, { restrained: 28 }].map((change) =>
      energyOf('2026-11-28', change),
    );
    expect(notesOnTime(events, items, DAY, TOKYO)).toEqual([
      'グリーンモード以外：蓄電池充電 3:30～6:30',
      '異常：6:55～8:50（コード 101）',
      '自立運転：18:20～19:55',
      '出力抑制：合計 1 時間 28 分',
    ]);
  });

  it('go on if they lasted until they were fetched', () => {
    const notes = (asked: string, period = DAY) => {
      const fault = event('fault', '2026-11-28T10:04', '2026-11-28T11:00');
      return notesOnTime(eventsOf({ periods: [fault] }, time(asked)), [], period, TOKYO);
    };
    expect(notes('2026-11-28T11:03')).toEqual(['異常：10:04～（継続中）']);
    expect(notes('2026-11-28T11:04')).toEqual(['異常：10:04～11:00']);
    // At the end of a day, nobody knows whether they do.
    const midnight = event('fault', '2026-11-28T23:04', '2026-11-29T00:00');
    const later = eventsOf({ periods: [midnight] }, time('2026-11-29T00:01'));
    expect(notesOnTime(later, [], DAY, TOKYO)).toEqual(['異常：23:04～24:00']);
  });

  it('have their dates in a week, and are not listed without end', () => {
    const faults = of(
      FAULT,
      event('fault', '2026-11-28T22:00', '2026-11-29T01:00'),
      event('fault', '2026-11-29T23:00', '2026-11-30T00:00', { code: 7 }),
      event('fault', '2026-11-29T23:00', '2026-11-30T00:00'),
      event('fault', '2026-11-29T23:00', '2026-11-30T00:00'),
    );
    expect(notesOnTime(faults, [], periodOf('week', '2026-11-28'), TOKYO)).toEqual([
      '異常：11月28日（土） 6:55～8:50（コード 101）、11月28日（土） 22:00～11月29日（日） 1:00、11月29日（日） 23:00～24:00（コード 7）、ほか 2 件',
    ]);
  });
});

it('leaves out kinds that only a newer server knows', () => {
  const unknown = { ...FAULT, kind: 'something_new' } as unknown as Event;
  expect(of(unknown)).toEqual(of());
});

describe('below bars', () => {
  const MONTH = periodOf('month', '2026-11-01');
  const rows = (change: Record<number, Partial<EnergyItem>>) =>
    rowsOf(
      MONTH,
      Array.from({ length: 30 }, (_, index) =>
        energyOf(`2026-11-${String(index + 1).padStart(2, '0')}`, {
          ...{ pv_wh: 1, has_data: true, samples: 1440 },
          ...change[index + 1],
        }),
      ),
      time('2026-12-24T12:00'),
      '2021-12-25',
      TOKYO,
    );
  const some = rows({
    3: { restrained: 95 },
    4: { restrained: 60 },
    12: { islanded: 95 },
    28: { faulty: 115, fault_code: 101 },
  });

  it('mark all of a bar, and the time of a mode', () => {
    const lanes = onBarAxis(of(...MODES), some);
    expect(lanes.map(({ name }) => name)).toEqual(['モード', '抑制', '異常', '自立']);
    const [modes, restraint, faults, islanded] = lanes.map(({ items }) => items);
    expect(modes).toEqual([{ look: 'part', text: '充電', from: 27 + 3.5 / 24, to: 27 + 6.5 / 24 }]);
    expect(restraint?.map(({ from, to }) => [Math.floor(from), Math.ceil(to)])).toEqual([
      [2, 3],
      [3, 4],
    ]);
    // With some room between two days.
    expect((restraint?.[1]?.from ?? 0) - (restraint?.[0]?.to ?? 0)).toBeGreaterThan(0.1);
    expect(faults?.[0]).toMatchObject({ look: 'high' });
    expect(islanded?.map(({ from }) => Math.floor(from))).toEqual([11]);
    expect(onBarAxis(of(), rows({}))).toEqual([]);
  });

  it('are said for each bar', () => {
    const events = of(...MODES);
    const words = (day: number) => {
      const row = some[day - 1];
      return row && wordsOf(events, row, MONTH, TOKYO);
    };
    expect(words(3)).toEqual(['出力抑制：1 時間 35 分']);
    expect(words(12)).toEqual(['自立運転：1 時間 35 分']);
    expect(words(28)).toEqual([
      '異常：1 時間 55 分（コード 101）',
      '3:30 から蓄電池充電',
      '6:30 からグリーンモード',
    ]);
    expect(words(29)).toEqual([]);
  });

  it('have all codes of a bar', () => {
    const events = of(
      FAULT,
      event('fault', '2026-11-28T12:00', '2026-11-28T13:00', { code: 205 }),
      event('fault', '2026-11-28T15:00', '2026-11-28T15:10', { code: 101 }),
    );
    const row = some[27];
    expect(row && wordsOf(events, row, MONTH, TOKYO)).toEqual([
      '異常：1 時間 55 分（コード 101、205）',
    ]);
    expect(notesOnBars(events, some, 'day')[0]).toBe('異常：28日（コード 101、205）');
    // The last one is known without them as well.
    expect(notesOnBars(of(), some, 'day')[0]).toBe('異常：28日（コード 101）');
  });

  it('are only counted if there are many', () => {
    const many = Array.from({ length: 5 }, (_, hour) =>
      mode(hour % 2 ? 'selling' : 'green', `2026-11-28T0${hour}:00`, `2026-11-28T0${hour + 1}:00`),
    );
    const row = rows({})[27];
    expect(row && wordsOf(of(...many), row, MONTH, TOKYO)).toEqual(['モードの切り替え：4 回']);
    expect(row && wordsOf(of(...many.slice(0, 4)), row, MONTH, TOKYO)).toHaveLength(3);
  });

  it('are listed by their names', () => {
    expect(notesOnBars(of(...MODES), some, 'day')).toEqual([
      'グリーンモード以外：蓄電池充電（28日）',
      '異常：28日（コード 101）',
      '自立運転：12日',
      '出力抑制：3日～4日',
    ]);
    expect(notesOnBars(of(), rows({}), 'day')).toEqual([]);
  });
});

it('writes a duration as short as it is clear', () => {
  expect([0, 5, 60, 95, 120].map(durationText)).toEqual([
    ...['0 分', '5 分', '1 時間', '1 時間 35 分', '2 時間'],
  ]);
});
