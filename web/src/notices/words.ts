import type { Site } from '../api/client';
import {
  dateIn,
  formatDay,
  formatFullDay,
  formatMinute,
  partsOf,
  sideBySide,
  withUnit,
} from '../format';
import { longText } from '../history/details/capacity';
import { codeText } from '../history/events';
import { PAST_FAULT } from '../present/notices';
import type { Event } from './useEvents';

const MINUTE_MS = 60_000;

/** What was the case all of the time that is beside it, whether or not it is known how that ended. */
const TITLES: Record<Event['kind'], string> = {
  fault: PAST_FAULT.title,
  islanded: '自立運転をしていました',
  collector_offline: 'コレクターと通信できませんでした',
  device_not_found: '蓄電システムが応答しませんでした',
};

/** Kinds that only a newer server knows are left out. */
export const isKnown = ({ kind }: Pick<Event, 'kind'>) => Object.hasOwn(TITLES, kind);

export const titleOf = ({ kind, code }: Event) =>
  `${TITLES[kind]}${kind === 'fault' ? codeText(code) : ''}`;

/** Whether only the steps are known in which it was the case. */
export const isInexact = ({ step_s }: Event) => step_s > 60;

/**
 * When it was, without the date on which it began. With how long that was, if it is known: 「11:14～14:13（2時間59分）」
 *
 * One that goes on is only shown if the stream says that it is over, see `overNow`.
 */
export function timeText(event: Event, timeZone: string): string {
  if (event.ending === 'ongoing') {
    return `${formatMinute(event.start, timeZone)}～（終わった時刻を確認しています）`;
  }
  // As they are shown, so that one can check how long it was.
  const minuteOf = (time: string) => Math.floor(Date.parse(time) / MINUTE_MS) * MINUTE_MS;
  const start = minuteOf(event.start);
  const end = minuteOf(event.end ?? event.start);
  const from = formatMinute(start, timeZone);
  const to = endText(start, end, timeZone);
  // It was the case at some time in there. Whether anybody has seen the end makes no difference to that.
  if (isInexact(event)) return withUnit(`${from}～${to}`, 'の間');
  if (event.ending === 'ended') return `${from}～${to}（${longText((end - start) / MINUTE_MS)}）`;
  const known =
    start < end
      ? `${withUnit(from, 'から')}${withUnit(to, 'までは')}続いていました。`
      : `${withUnit(from, '時点')}のことです。`;
  return `${known}${UNKNOWN}`;
}

/** The readings have stopped, something else hides it, or nobody was there to ask. */
const UNKNOWN = 'その後は分かりません。';

/** With the date if that is not the same as that of the start. */
function endText(start: number, end: number, timeZone: string): string {
  const [first, last, next] = [start, end - 1, end].map((time) => dateIn(time, timeZone));
  if (start < end && first !== last) {
    return sideBySide(dayText(next ?? '', first ?? ''), formatMinute(end, timeZone));
  }
  // Midnight is of the next day.
  return start < end && next !== last ? '24:00' : formatMinute(end, timeZone);
}

/** 「12月24日（木）」, with the year if that is not the same as that of `other`. */
export const dayText = (date: string, other: string) =>
  partsOf(date).year === partsOf(other).year ? formatDay(date) : formatFullDay(date);

/** Why some times are not exact, and that their end need not have been seen. Nothing if all of them are exact. */
export function inexactText(events: readonly Event[]): string | null {
  const steps = [...new Set(events.filter(isInexact).map(({ step_s }) => step_s))];
  if (steps.length === 0) return null;
  const names = steps
    .sort((one, other) => one - other)
    .map((step) => (step % 3600 === 0 ? withUnit(step / 3600, '時間') : withUnit(step / 60, '分')));
  return `「～の間」とあるものは、${names.join('または')}ごとの記録しか残っていないため、正確な時刻や、いつまで続いたかは分かりません。`;
}

/** What is only known since some day. The others follow from the readings, so nothing has to be said about them. */
const RECORDED: Record<Event['kind'], string | null> = {
  fault: null,
  islanded: null,
  collector_offline: 'コレクターと通信できなかった時間',
  device_not_found: '蓄電システムが応答しなかった時間',
};

export function recordedText(since: string, { timezone }: Site, today: string): string {
  const day = dayText(dateIn(since, timezone), today);
  const what = Object.values(RECORDED).filter((text) => text !== null);
  return `${what.join('と、')}は、${withUnit(day, 'から')}記録しています。それより前にあったかどうかは分かりません。`;
}

/** What was looked for in vain. */
export function nothingText(olderBefore: string | null, today: string): string {
  const since =
    olderBefore === null ? '' : `、${withUnit(dayText(olderBefore, today), '以降には')}`;
  return `これまでのお知らせは${since}見つかりませんでした。`;
}
