import type { Site } from '../api/client';
import { formatMoment } from '../format';
import type { LiveSnapshot } from '../live/connection';
import type { NoticeProps, Text } from '../ui/Notice';
import { type Condition, noticeText } from './condition';

export const FAULT = {
  title: '機器に異常があります',
  advice:
    '蓄電システムのリモコンで内容を確認してください。異常が続く場合は、販売店に相談してください。',
};
/** Whether it is still there cannot be known without new values. */
export const PAST_FAULT = { ...FAULT, title: '機器に異常がありました' };

/** The device does not say why, so nothing here may say that there is a power cut. */
export const ISLANDED = {
  title: '自立運転中です',
  advice:
    '蓄電システムが、電力会社からの電気を使わずに動いています。停電などのときに、この運転になります。',
};
/** Whether it still does cannot be known, and this has to say so. */
export const PAST_ISLANDED = {
  title: '自立運転中でした',
  advice: '蓄電システムが、電力会社からの電気を使わずに動いていました。今の状態は分かりません。',
};

/** Whether it only says why there are no values yet, and what comes next. */
export const isReason = ({ notice }: Condition) =>
  notice === 'no_collector' || notice === 'no_reading';

/** When the last reading was, with the date if necessary. */
export const lastReadingOf = ({ reading }: LiveSnapshot, { timezone }: Site, minute: number) =>
  reading && formatMoment(reading.value.ts, timezone, minute);

/**
 * All that users should know of the present state of a home, on every screen that says it. Always in the same order and
 * number, with what matters most first. Those with nothing to say have no text.
 *
 * `place` is where the values appear once they are there.
 */
export function noticesOf(
  site: Site,
  live: LiveSnapshot,
  condition: Condition,
  minute: number,
  place?: string,
): NoticeProps[] {
  const { notice, isStale } = condition;
  const { reading, state } = live;
  const lastReading = lastReadingOf(live, site, minute);
  // When the collector has just come back, new values are only a moment away.
  const isPast = isStale && (notice !== null || state?.collector.connection === 'connecting');
  return [
    {
      kind: isReason(condition) ? 'info' : 'warning',
      text: notice && withAddress(noticeText(notice, site.role, place), site),
      lastReading,
    },
    {
      kind: 'fault',
      text: reading?.value.fault ? (isPast ? PAST_FAULT : FAULT) : null,
      asOf: isPast ? lastReading : null,
    },
    // Unlike a fault, this comes with the state, which says nothing new until the server is there again. So it is past
    // as soon as the values are old, whatever the reason.
    {
      kind: 'warning',
      text: state?.grid === 'islanded' ? (isStale ? PAST_ISLANDED : ISLANDED) : null,
      asOf: isStale ? lastReading : null,
    },
  ];
}

const withAddress = ({ link, ...text }: Text, { id }: Site): Text =>
  link ? { ...text, link: { ...link, to: `/sites/${id}/${link.to}` } } : text;
