import { type FormEvent, type ReactNode, useState } from 'react';
import { useNavigate } from 'react-router';
import type { Site } from '../api/client';
import { partsOf, tight } from '../format';
import { CalendarIcon, ChevronLeftIcon, ChevronRightIcon } from '../layout/icons';
import { Sheet } from '../layout/Sheet';
import { STAY } from '../pages/Heading';
import { Segments } from '../ui/Segments';
import ui from '../ui/ui.module.css';
import { useAddress } from './address';
import styles from './PeriodBar.module.css';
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
  periodOf,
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
                  // Begins with what is shown, also after moving.
                  key={`${period.kind} ${period.date}`}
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
      className={ui.button}
      data-bare
      aria-label={label}
      aria-disabled={run === null}
      onClick={() => run?.()}
    >
      {children}
    </button>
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
  period: Period;
  limits: Limits;
  onChoose: (date: string) => void;
}

/**
 * Where a period is chosen directly. With a button, because while somebody types a year, browsers already
 * report 0002, 0020 and 0202.
 */
function PeriodForm({ period, limits, onChoose }: FormProps) {
  const { kind, date } = period;
  const [month, setMonth] = useState(() => within(date, limits));
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (kind === 'month' || kind === 'year') return onChoose(chosenIn(kind, month, date, limits));
    // Any day will do: the period that contains it is shown.
    const chosen = new FormData(event.currentTarget).get('date');
    if (typeof chosen === 'string' && isDate(chosen)) onChoose(chosen);
  };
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
      <button type="submit">表示</button>
    </form>
  );
}

interface MonthFieldsProps {
  /** Any day of the month. */
  month: string;
  setMonth: (month: string) => void;
  hasMonths: boolean;
  limits: Limits;
}

/** Two lists and not `<input type="month">`, which several browsers do not have. */
function MonthFields({ month: chosen, setMonth, hasMonths, limits }: MonthFieldsProps) {
  const today = partsOf(limits.today);
  // As long as the first one is not known, any that a device can have.
  const first = partsOf(limits.first ?? periodOf('all', limits.today).from);
  const { year, month } = partsOf(chosen);
  const years = range(first.year, today.year);
  const monthsOf = (year: number) =>
    range(year === first.year ? first.month : 1, year === today.year ? today.month : 12);
  const choose = (year: number, month: number) => {
    const months = monthsOf(year);
    const nearest = Math.min(Math.max(month, months[0] ?? 1), months.at(-1) ?? 12);
    setMonth(`${year}-${String(nearest).padStart(2, '0')}-01`);
  };
  return (
    <>
      <label>
        年
        <select
          name="year"
          value={year}
          onChange={({ target }) => choose(Number(target.value), month)}
        >
          {years.reverse().map((year) => (
            <option key={year} value={year}>
              {tight(year, '年')}
            </option>
          ))}
        </select>
      </label>
      {hasMonths && (
        <label>
          月
          <select
            name="month"
            value={month}
            onChange={({ target }) => choose(year, Number(target.value))}
          >
            {monthsOf(year).map((month) => (
              <option key={month} value={month}>
                {tight(month, '月')}
              </option>
            ))}
          </select>
        </label>
      )}
    </>
  );
}

function range(from: number, to: number): number[] {
  return Array.from({ length: Math.max(to - from + 1, 0) }, (_, index) => from + index);
}
