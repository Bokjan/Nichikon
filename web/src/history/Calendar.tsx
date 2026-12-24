import { type KeyboardEvent, useEffect, useRef, useState } from 'react';
import { addDays, addMonths, formatFullDay, formatMonth, partsOf } from '../format';
import { ChevronLeftIcon, ChevronRightIcon } from '../layout/icons';
import ui from '../ui/ui.module.css';
import styles from './Calendar.module.css';
import { MonthFields, StepButton } from './parts';
import { KINDS, type Limits, type Period, within } from './period';

interface Props {
  /** A day or a week. */
  period: Period;
  limits: Limits;
  onChoose: (date: string) => void;
}

/** From Monday on. */
const WEEKDAYS = ['月', '火', '水', '木', '金', '土', '日'];
/** As many as any month touches, so that the buttons do not move from one to the next. */
const WEEKS = 6;

/** A month whose days can be pressed. Only where there is a mouse: a phone has a better one. */
export function Calendar({ period, limits, onChoose }: Props) {
  /** Where the keyboard is, and so the month that is shown. */
  const [day, setDay] = useState(() => within(period.date, limits));
  const grid = useRef<HTMLTableElement>(null);
  /** Whether the keys have moved it, and the focus has to follow. */
  const hasMoved = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: each time that it is another day
  useEffect(() => {
    if (hasMoved.current) grid.current?.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
    hasMoved.current = false;
  }, [day]);

  const { first, today } = limits;
  const month = KINDS.month.from(day);
  const start = KINDS.week.from(month);
  const isPossible = (date: string) => date <= today && (first === null || first <= date);
  const show = (date: string) => setDay(within(date, limits));
  const step = (count: 1 | -1) => {
    const isEnd = count === 1 ? KINDS.month.to(month) > today : first !== null && month <= first;
    return isEnd ? null : () => show(addMonths(day, count));
  };
  const press = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const monday = KINDS.week.from(day);
    const months = event.shiftKey ? 12 : 1;
    const next = {
      ArrowLeft: addDays(day, -1),
      ArrowRight: addDays(day, 1),
      ArrowUp: addDays(day, -7),
      ArrowDown: addDays(day, 7),
      Home: monday,
      End: addDays(monday, 6),
      PageUp: addMonths(day, -months),
      PageDown: addMonths(day, months),
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    hasMoved.current = within(next, limits) !== day;
    show(next);
  };

  return (
    <div className={styles.calendar}>
      <div className={styles.head}>
        <StepButton label="前の月" run={step(-1)}>
          <ChevronLeftIcon />
        </StepButton>
        <MonthFields month={day} setMonth={show} limits={limits} hasMonths isNameHidden />
        <StepButton label="次の月" run={step(1)}>
          <ChevronRightIcon />
        </StepButton>
      </div>
      <table
        ref={grid}
        // biome-ignore lint/a11y/noNoninteractiveElementToInteractiveRole: a grid can be a table
        role="grid"
        className={styles.grid}
        data-kind={period.kind}
        onKeyDown={press}
      >
        <caption className={ui.hidden} aria-live="polite">
          {formatMonth(month)}
        </caption>
        <thead>
          <tr>
            {WEEKDAYS.map((name) => (
              <th key={name} scope="col" aria-label={`${name}曜日`}>
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: WEEKS }, (_, week) => addDays(start, week * 7)).map((monday) => (
            <tr key={monday}>
              {WEEKDAYS.map((name, index) => {
                const date = addDays(monday, index);
                return (
                  // In a grid, it is a cell of that.
                  // biome-ignore lint/a11y/useAriaPropsSupportedByRole: see above
                  <td key={name} aria-selected={period.from <= date && date < period.to}>
                    <button
                      type="button"
                      tabIndex={date === day ? 0 : -1}
                      data-start={date === day || undefined}
                      data-beside={KINDS.month.from(date) !== month || undefined}
                      aria-label={formatFullDay(date)}
                      aria-current={date === today ? 'date' : undefined}
                      aria-disabled={!isPossible(date) || undefined}
                      onClick={() => isPossible(date) && onChoose(date)}
                    >
                      {partsOf(date).day}
                    </button>
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
