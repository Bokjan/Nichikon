import { type FormEvent, type ReactNode, useState } from 'react';
import { useNavigate } from 'react-router';
import type { Site } from '../api/client';
import { CalendarIcon, ChevronLeftIcon, ChevronRightIcon } from '../layout/icons';
import { Sheet } from '../layout/Sheet';
import { STAY } from '../pages/Heading';
import { Segments } from '../ui/Segments';
import ui from '../ui/ui.module.css';
import { useMouse } from '../ui/useMouse';
import { useAddress } from './address';
import { Calendar } from './Calendar';
import styles from './PeriodBar.module.css';
import { MonthFields, StepButton } from './parts';
import {
  type Choice,
  chosenIn,
  isDate,
  KINDS,
  type Kind,
  type Limits,
  longestTitleOf,
  moved,
  type Period,
  titleOf,
  within,
} from './period';

interface Props {
  site: Site;
  /** What the address says. The buttons go on from here. */
  choice: Choice;
  period: Period;
  /** The period of what is on the screen, which is still the one before for a moment. */
  shown: Period;
  limits: Limits;
  /** What else can be chosen, about how it is shown. */
  children?: ReactNode;
}

const KIND_OPTIONS = (Object.keys(KINDS) as Kind[]).map((value) => ({
  value,
  name: KINDS[value].name,
}));

/** Which period is shown, and the ways to another one. */
export function PeriodBar({ site, choice, period, shown, limits, children }: Props) {
  const navigate = useNavigate();
  // The focus stays here, so that one can go on.
  const addressOf = useAddress(site);
  const go = (choice: Choice) => void navigate(addressOf(choice), { state: STAY });
  const { moves } = KINDS[period.kind];
  /** How often the choice has been closed. */
  const [count, setCount] = useState(0);
  const step = (count: 1 | -1) => {
    const date = moved(period, count, limits);
    return date === null ? null : () => go({ kind: period.kind, date });
  };
  const isPresent = period.from <= limits.today && limits.today < period.to;
  const title = titleOf(shown, limits.first);
  return (
    <div className={styles.bar}>
      <Segments
        className={styles.kinds}
        legend="期間の種類"
        options={KIND_OPTIONS}
        value={period.kind}
        onChoose={(kind) => go({ kind, date: choice.date })}
      />
      {/* All of the time leads nowhere else. The room stays, so that the other buttons do not move. */}
      <button
        type="button"
        className={`${ui.button} ${styles.present}`}
        data-none={!moves || undefined}
        aria-disabled={isPresent}
        onClick={() => !isPresent && go({ kind: period.kind, date: null })}
      >
        {(moves ?? KINDS.day.moves)?.present}
      </button>
      <div className={styles.steps}>
        {moves ? (
          <>
            <StepButton label={moves.previous} run={step(-1)}>
              <ChevronLeftIcon />
            </StepButton>
            <Sheet
              title={moves.choose}
              onToggle={(isOpen) => !isOpen && setCount((count) => count + 1)}
              buttonLabel={`${title}、${moves.choose}`}
              button={
                <span className={styles.title}>
                  <Title text={title} kind={shown.kind} />
                  <CalendarIcon />
                </span>
              }
            >
              {(close) => (
                <PeriodForm
                  // Begins with what is shown each time.
                  key={`${period.kind} ${period.date} ${count}`}
                  {...{ period, limits }}
                  onChoose={(date) => {
                    close();
                    go({ kind: period.kind, date });
                  }}
                />
              )}
            </Sheet>
            <StepButton label={moves.next} run={step(1)}>
              <ChevronRightIcon />
            </StepButton>
          </>
        ) : (
          <p className={`${styles.title} ${styles.only}`}>
            <Title text={title} kind={shown.kind} />
          </p>
        )}
      </div>
      <div className={styles.controls}>{children}</div>
      {/* The buttons keep the focus, and so say nothing about what has changed. */}
      <p role="status" className={ui.hidden}>
        {title}
      </p>
    </div>
  );
}

/** The name of a period, with room for the longest one of its kind. */
function Title({ text, kind }: { text: string; kind: Kind }) {
  return (
    <span className={styles.room} data-longest={longestTitleOf(kind)}>
      {/* Breaks between the two days of a week if it has to. */}
      <span>
        {text.split(/(?=～)/).map((part) => (
          <span key={part} className={styles.part}>
            {part}
          </span>
        ))}
      </span>
    </span>
  );
}

interface FormProps {
  /** With which it begins. */
  period: Period;
  limits: Limits;
  /** What the button does. A calendar has none. */
  action?: string;
  onChoose: (date: string) => void;
}

/**
 * Where a period is chosen directly. With a button, because while somebody types a year, browsers already
 * report 0002, 0020 and 0202.
 */
export function PeriodForm({ period, limits, action = '表示', onChoose }: FormProps) {
  const { kind, date } = period;
  const isMouse = useMouse();
  const [month, setMonth] = useState(() => within(date, limits));
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (kind === 'month' || kind === 'year') return onChoose(chosenIn(kind, month, date, limits));
    // Any day will do: the period that contains it is shown.
    const chosen = new FormData(event.currentTarget).get('date');
    if (typeof chosen === 'string' && isDate(chosen)) onChoose(chosen);
  };
  if (isMouse && (kind === 'day' || kind === 'week')) {
    return <Calendar {...{ period, limits, onChoose }} />;
  }
  return (
    <form className={styles.form} onSubmit={submit}>
      {kind === 'month' || kind === 'year' ? (
        <MonthFields {...{ month, setMonth, limits }} hasMonths={kind === 'month'} />
      ) : (
        <label>
          日付
          <input
            type="date"
            name="date"
            required
            defaultValue={date}
            min={limits.first ?? undefined}
            max={limits.today}
          />
        </label>
      )}
      <button type="submit">{action}</button>
    </form>
  );
}
