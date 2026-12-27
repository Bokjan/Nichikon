import { describe, expect, it } from 'vitest';
import same from '../../../crates/server/tests/notices.json';
import { dateIn, formatDay, formatMinute, sideBySide } from '../format';
import { codeText } from '../history/events';
import { noticeText } from '../present/condition';
import { FAULT, ISLANDED, PAST_FAULT, PAST_ISLANDED } from '../present/notices';
import { HOME } from '../test/server';
import type { Event } from './useEvents';
import { inexactText, isKnown, nothingText, recordedText, timeText, titleOf } from './words';

const event = (change: Partial<Event> = {}): Event => ({
  kind: 'fault',
  start: '2026-12-22T06:12:00Z',
  end: '2026-12-22T06:59:00Z',
  ending: 'ended',
  code: null,
  step_s: 60,
  is_new: false,
  ...change,
});

const text = (change: Partial<Event>) => timeText(event(change), 'Asia/Tokyo');

describe('the time of an event', () => {
  it('has start, end and length if it has ended', () => {
    expect(text({})).toBe('15:12～15:59（47分）');
    // Of what is shown, not of the seconds.
    const recorded = { start: '2026-12-22T06:12:50Z', end: '2026-12-22T06:18:10Z' };
    expect(text(recorded)).toBe('15:12～15:18（6分）');
  });

  it('has the date of the end if that is another day, and the year if that is another one', () => {
    expect(text({ end: '2026-12-23T08:30:00Z' })).toBe('15:12～12月23日（水） 17:30（26時間）');
    expect(text({ start: '2026-12-31T14:00:00Z', end: '2026-12-31T16:00:00Z' })).toBe(
      '23:00～2027年1月1日（金） 1:00（2時間）',
    );
  });

  it('ends at 24:00 of the same day', () => {
    expect(text({ end: '2026-12-22T15:00:00Z' })).toBe('15:12～24:00（8時間48分）');
    expect(text({ end: '2026-12-23T15:00:00Z' })).toBe('15:12～12月24日（木） 0:00（33時間）');
  });

  it('is that of the home', () => {
    expect(timeText(event(), 'UTC')).toBe('6:12～6:59（47分）');
  });

  it('claims neither an end nor a length if nobody knows how it went on', () => {
    expect(text({ ending: 'unknown' })).toBe(
      '15:12から15:59までは続いていました。その後は分かりません。',
    );
    expect(text({ ending: 'unknown', end: '2026-12-22T06:12:40Z' })).toBe(
      '15:12時点のことです。その後は分かりません。',
    );
  });

  it('is still open just after the end', () => {
    expect(text({ ending: 'ongoing', end: null })).toBe('15:12～（終わった時刻を確認しています）');
  });

  it('is not more exact than what is known, and has no length then', () => {
    const hours = {
      ...{ start: '2026-03-21T18:00:00Z', end: '2026-03-21T20:00:00Z' },
      step_s: 3600,
    };
    expect(text(hours)).toBe('3:00～5:00の間');
    expect(text({ ...hours, ending: 'unknown' })).toBe('3:00～5:00の間');
    expect(inexactText([event()])).toBeNull();
    expect(inexactText([event(), event(hours)])).toBe(
      '「～の間」とあるものは、1時間ごとの記録しか残っていないため、正確な時刻や、いつまで続いたかは分かりません。',
    );
    expect(inexactText([event(hours), event({ step_s: 900 })])).toContain(
      '15分または1時間ごとの記録',
    );
  });
});

it('says of all events what was the case, and of a fault its code', () => {
  expect(titleOf(event({ kind: 'islanded' }))).toBe('自立運転をしていました');
  expect(titleOf(event({ code: 101 }))).toBe('機器に異常がありました（コード101）');
  expect(titleOf(event())).toBe('機器に異常がありました');
  for (const kind of ['islanded', 'collector_offline', 'device_not_found'] as const) {
    expect(titleOf(event({ kind }))).toMatch(/(でした|ました)$/);
  }
});

it('leaves out what only a newer server knows', () => {
  expect(isKnown(event())).toBe(true);
  expect(isKnown(event({ kind: 'toString' as Event['kind'] }))).toBe(false);
});

it('says from when on it knows, by the day at the home, and never that there was nothing', () => {
  const since = (today: string) => recordedText('2026-06-29T15:00:00Z', HOME, today);
  expect(since('2026-12-24')).toBe(
    'コレクターと通信できなかった時間と、蓄電システムが応答しなかった時間は、6月30日（火）から記録しています。それより前にあったかどうかは分かりません。',
  );
  expect(since('2027-01-01')).toContain('、2026年6月30日（火）から記録しています。');
  expect(nothingText('2026-11-24', '2026-12-24')).toBe(
    'これまでのお知らせは、11月24日（火）以降には見つかりませんでした。',
  );
  expect(nothingText(null, '2026-12-24')).toBe('これまでのお知らせは見つかりませんでした。');
});

/** A notification leads here, so both have to speak of the same thing. The server compares its texts with this file. */
describe('the words are those of the notifications', () => {
  it('for what they are about', () => {
    const titles: Record<Event['kind'], string[]> = {
      fault: [FAULT.title, PAST_FAULT.title],
      islanded: [ISLANDED.title, PAST_ISLANDED.title],
      collector_offline: [noticeText('collector', 'owner').title],
      device_not_found: [noticeText('device', 'owner').title],
    };
    const kinds = Object.keys(titles) as Event['kind'][];
    expect(kinds.sort()).toEqual(Object.keys(same.beginnings).sort());
    for (const kind of kinds) {
      for (const title of [...titles[kind], titleOf(event({ kind }))]) {
        expect(title.startsWith(same.beginnings[kind]), title).toBe(true);
      }
    }
  });

  it('for the code of a fault', () => {
    expect(codeText(same.code.code)).toBe(same.code.text);
  });

  it('for a day and a time', () => {
    for (const { time, zone, text } of same.moments) {
      const day = formatDay(dateIn(time, zone));
      expect(sideBySide(day, formatMinute(time, zone))).toBe(text);
    }
  });
});
