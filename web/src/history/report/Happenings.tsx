import type { ReactNode } from 'react';
import { Link } from 'react-router';
import ui from '../../ui/ui.module.css';
import { longText } from '../details/capacity';
import { lackingIn } from '../EventNotes';
import { eventsOf, unusualIn } from '../events';
import { addressOf } from '../period';
import { type Row, runsOf } from '../rows';
import { type Content, choiceOf } from './content';
import facts from './Facts.module.css';
import { NotesBelow } from './parts';
import { absentText, lacksReadings, missingText } from './statements';

/** What was different from usual, and on which days or in which months. */
export function Happenings({ data, site, limits, period, summary, rows }: Content) {
  const { value, time, hasFailed } = data.events;
  const unit = period.kind === 'month' ? 'day' : 'month';
  const events = value && time !== null ? eventsOf(value, time) : null;
  const all = events ? unusualIn(events, rows) : [];
  const isNew = limits.first !== null && period.from < limits.first;
  const missing = missingText(summary);
  const absent = events && absentText(all, summary, rows, isNew);
  const when = (isMeant: (row: Row) => boolean) =>
    runsOf(rows, unit, isMeant).map(({ name, first }) => (
      <Link key={name} to={addressOf(site.id, choiceOf(first.date ?? '', unit))}>
        {name}
      </Link>
    ));
  return (
    <section aria-labelledby="happenings" className={ui.card}>
      <div className={ui.head}>
        <h2 id="happenings" className={ui.title}>
          出来事
        </h2>
      </div>
      <dl className={facts.happenings}>
        {all.map(({ kind, name, about, minutes, isMeant }) => (
          <Happening
            key={`${kind} ${name}`}
            name={`${name}${about}`}
            length={minutes === null ? null : longLength(minutes)}
          >
            {when(isMeant)}
          </Happening>
        ))}
        {missing !== null && (
          <Happening name="測定の途切れ" length={`合計${missing}`}>
            {when(lacksReadings)}
          </Happening>
        )}
      </dl>
      {absent && <p className={facts.absent}>{absent}</p>}
      <NotesBelow
        notes={[
          ...lackingIn({ ...data.events, hasFailed }, null, undefined),
          ...(value && value.truncated.length > 0
            ? ['件数が多いため、新しいものだけを表示しています。']
            : []),
        ]}
        sign=""
      />
    </section>
  );
}

interface HappeningProps {
  name: string;
  length: string | null;
  children: ReactNode;
}

const Happening = ({ name, length, children }: HappeningProps) => (
  <div>
    <dt>{name}</dt>
    <dd>
      <span className={facts.runs}>{children}</span>
      {length !== null && <span className={facts.about}>{length}</span>}
    </dd>
  </div>
);

const longLength = (minutes: number) => `合計${longText(minutes)}`;
