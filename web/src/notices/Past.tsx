import { useEffect, useId, useRef, useState } from 'react';
import type { Events, Site } from '../api/client';
import { isTemporary } from '../api/errors';
import { messageFor } from '../api/messages';
import { dateIn, formatMoment, withUnit } from '../format';
import { addressOf } from '../history/period';
import { Waiting } from '../pages/Message';
import { Notice } from '../present/Notice';
import { Badge } from '../ui/Badge';
import { Group, LinkRow } from '../ui/Rows';
import ui from '../ui/ui.module.css';
import styles from './Notices.module.css';
import { isShown } from './state';
import { type Event, type EventLists, keyOf, type List } from './useEvents';
import { dayText, inexactText, nothingText, timeText, titleOf } from './words';

interface Props {
  site: Site;
  lists: EventLists;
  /** The kinds that are not the case now, whatever the lists say. */
  over: ReadonlySet<Event['kind']>;
  /** The present minute. */
  minute: number;
}

/**
 * What is over, or of which nobody knows how it went on: the newest first, by the day on which it began. What goes on
 * is only in the other part.
 */
export function Past({ site, lists, over, minute }: Props) {
  const { recent, older, isNew } = lists;
  const id = useId();
  const content = useRef<HTMLElement>(null);
  const [isOpen, setOpen] = useState(false);
  const pastOf = (list: Events | null) =>
    (list?.events ?? []).filter((event) => isShown(event, over, NONE));
  const first = pastOf(recent.value);
  const others = pastOf(older.value);
  // One of the first list can have begun before all of the other.
  const shown = isOpen ? [...first, ...others].sort(byStart) : first;
  const today = dateIn(minute, site.timezone);
  const before = recent.value?.older_before ?? null;
  const hasOlder = before !== null;
  const isAnswered = hasOlder && older.value !== null;
  const wasPressed = useRef(false);

  // The button with the focus is gone. What took its place gets it, as soon as that is there.
  useEffect(() => {
    if (!isOpen || !isAnswered || !wasPressed.current) return;
    wasPressed.current = false;
    if (document.activeElement !== document.body) return;
    const targets = content.current?.querySelectorAll<HTMLElement>('li a, [data-none]') ?? [];
    targets[others[0] ? shown.indexOf(others[0]) : first.length]?.focus();
  });

  const inexact = inexactText(shown);
  const isCut = [recent.value, isOpen ? older.value : null].some(
    (list) => list && list.truncated.length > 0,
  );
  return (
    <section ref={content} aria-labelledby={id} className={styles.part}>
      <div className={styles.head}>
        <h2 id={id} className={styles.title}>
          これまで
        </h2>
        {recent.asOf !== null && (
          <span className={ui.remark}>
            {withUnit(formatMoment(recent.asOf, site.timezone, minute), '時点')}
          </span>
        )}
      </div>
      <Failure list={recent} title="これまでのお知らせを取得できません" />
      {recent.value === null && recent.failure === null && <Waiting />}
      {recent.value && first.length === 0 && (
        <p className={ui.card}>{nothingText(before, today)}</p>
      )}
      {byDay(shown, site).map(({ date, events }) => (
        <Group key={date} title={dayText(date, today)} level={3}>
          {events.map((event) => (
            <Row
              key={`${keyOf(event)} ${event.code}`}
              {...{ event, site, date }}
              isNew={isNew(event)}
            />
          ))}
        </Group>
      ))}
      {hasOlder && isOpen && (
        <>
          <Failure list={older} title="これより前のお知らせを取得できません" />
          {older.value === null && older.failure === null && <Waiting />}
        </>
      )}
      {isAnswered && others.length === 0 ? (
        <p data-none tabIndex={-1} className={styles.note}>
          これより前のお知らせは見つかりませんでした。
        </p>
      ) : (
        hasOlder &&
        !isOpen && (
          <button
            type="button"
            className={`${ui.action} ${styles.older}`}
            onClick={() => {
              wasPressed.current = true;
              setOpen(true);
            }}
          >
            これより前のお知らせを表示
            {others.some(isNew) && <Badge>新着</Badge>}
          </button>
        )
      )}
      {isCut && <p className={styles.note}>件数が多いため、新しいものだけを表示しています。</p>}
      {inexact && <p className={styles.note}>{inexact}</p>}
    </section>
  );
}

/** Of what goes on, only what is over by now belongs here. */
const NONE: ReadonlySet<Event['kind']> = new Set();

const byStart = (one: Event, other: Event) => Date.parse(other.start) - Date.parse(one.start);

/** They are in order, and stay so. */
function byDay(events: readonly Event[], { timezone }: Site) {
  const days: { date: string; events: Event[] }[] = [];
  for (const event of events) {
    const date = dateIn(event.start, timezone);
    const day = days.find((day) => day.date === date);
    if (day) day.events.push(event);
    else days.push({ date, events: [event] });
  }
  return days;
}

interface RowProps {
  event: Event;
  site: Site;
  /** On which it began. */
  date: string;
  isNew: boolean;
}

function Row({ event, site, date, isNew }: RowProps) {
  return (
    <LinkRow
      to={addressOf(site.id, { kind: 'day', date })}
      label={titleOf(event)}
      remark={
        <>
          {isNew && (
            <>
              <Badge>新着</Badge>{' '}
            </>
          )}
          {timeText(event, site.timezone)}
        </>
      }
    />
  );
}

/** Always there, so that screen readers notice it. */
function Failure({ list: { failure }, title }: { list: List; title: string }) {
  const next = isTemporary(failure) ? 'つながると自動で表示します。' : '自動でもう一度試します。';
  return (
    <Notice
      kind="warning"
      text={failure === null ? null : { title, advice: `${messageFor(failure)}${next}` }}
    />
  );
}
