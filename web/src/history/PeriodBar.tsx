import type { FormEvent, ReactNode } from 'react';
import { useNavigate } from 'react-router';
import type { Site } from '../api/client';
import { CalendarIcon, ChevronLeftIcon, ChevronRightIcon } from '../layout/icons';
import { Sheet } from '../layout/Sheet';
import { STAY } from '../pages/Heading';
import styles from './PeriodBar.module.css';
import {
  addressOf,
  type Choice,
  isDate,
  KINDS,
  type Kind,
  type Limits,
  longestTitleOf,
  moved,
  type Period,
  titleOf,
} from './period';

interface Props {
  site: Site;
  /** What the address says. The buttons go on from here. */
  choice: Choice;
  period: Period;
  /** The period of what is on the screen, which is still the one before for a moment. */
  shown: Period;
  limits: Limits;
}

/** Which period is shown, and the ways to another one. */
export function PeriodBar({ site, choice, period, shown, limits }: Props) {
  const navigate = useNavigate();
  // The focus stays here, so that one can go on.
  const go = (choice: Choice) => void navigate(addressOf(site.id, choice), { state: STAY });
  const rules = KINDS[period.kind];
  const step = (count: 1 | -1) => {
    const date = moved(period, count, limits);
    return date === null ? null : () => go({ kind: period.kind, date });
  };
  const isPresent = period.from <= limits.today && limits.today < period.to;
  const title = titleOf(shown);
  return (
    <div className={styles.bar}>
      <fieldset className={styles.kinds}>
        <legend className={styles.hidden}>期間の種類</legend>
        {(Object.keys(KINDS) as Kind[]).map((kind) => (
          <button
            key={kind}
            type="button"
            aria-pressed={kind === period.kind}
            onClick={() => kind !== period.kind && go({ kind, date: choice.date })}
          >
            {KINDS[kind].name}
          </button>
        ))}
      </fieldset>
      <button
        type="button"
        className={styles.present}
        aria-disabled={isPresent}
        onClick={() => !isPresent && go({ kind: period.kind, date: null })}
      >
        {rules.present}
      </button>
      <div className={styles.steps}>
        <StepButton label={rules.previous} run={step(-1)}>
          <ChevronLeftIcon />
        </StepButton>
        <Sheet
          title="日付を選ぶ"
          buttonLabel={`${title}、日付を選ぶ`}
          button={
            <span className={styles.title}>
              <span className={styles.room} data-longest={longestTitleOf(shown.kind)}>
                {/* Breaks between the two days of a week if it has to. */}
                <span>
                  {title.split(/(?=～)/).map((part) => (
                    <span key={part} className={styles.part}>
                      {part}
                    </span>
                  ))}
                </span>
              </span>
              <CalendarIcon />
            </span>
          }
        >
          {(close) => (
            <DateForm
              // Begins with what is shown, also after moving.
              key={period.date}
              date={period.date}
              limits={limits}
              onChoose={(date) => {
                close();
                go({ kind: period.kind, date });
              }}
            />
          )}
        </Sheet>
        <StepButton label={rules.next} run={step(1)}>
          <ChevronRightIcon />
        </StepButton>
      </div>
      {/* The buttons keep the focus, and so say nothing about what has changed. */}
      <p role="status" className={styles.hidden}>
        {title}
      </p>
    </div>
  );
}

interface StepProps {
  label: string;
  /** `null` if there is nothing. The button stays, and with it the focus. */
  run: (() => void) | null;
  children: ReactNode;
}

function StepButton({ label, run, children }: StepProps) {
  return (
    <button
      type="button"
      className={styles.step}
      aria-label={label}
      aria-disabled={run === null}
      onClick={() => run?.()}
    >
      {children}
    </button>
  );
}

interface DateFormProps {
  date: string;
  limits: Limits;
  onChoose: (date: string) => void;
}

/**
 * With a button, because while somebody types a year, browsers already report 0002, 0020 and 0202.
 * Any day will do: the period that contains it is shown.
 */
function DateForm({ date, limits: { first, today }, onChoose }: DateFormProps) {
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const chosen = new FormData(event.currentTarget).get('date');
    if (typeof chosen === 'string' && isDate(chosen)) onChoose(chosen);
  };
  return (
    <form className={styles.form} onSubmit={submit}>
      <label>
        日付
        <input
          type="date"
          name="date"
          required
          defaultValue={date}
          min={first ?? undefined}
          max={today}
        />
      </label>
      <button type="submit">表示</button>
    </form>
  );
}
