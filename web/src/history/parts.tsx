import type { ReactNode } from 'react';
import { partsOf, withUnit } from '../format';
import { Select } from '../ui/Select';
import ui from '../ui/ui.module.css';
import { type Limits, periodOf } from './period';

interface StepProps {
  label: string;
  /** `null` if there is nothing. The button stays, and with it the focus. */
  run: (() => void) | null;
  /** Whether it stands alone, and not beside the name of what it changes. */
  isAlone?: boolean;
  children: ReactNode;
}

/** Leads to what is before or after. */
export function StepButton({ label, run, isAlone = false, children }: StepProps) {
  return (
    <button
      type="button"
      className={ui.button}
      data-bare={!isAlone || undefined}
      aria-label={label}
      aria-disabled={run === null}
      onClick={() => run?.()}
    >
      {children}
    </button>
  );
}

interface MonthFieldsProps {
  /** Any day of the month. */
  month: string;
  setMonth: (month: string) => void;
  hasMonths: boolean;
  limits: Limits;
  isNameHidden?: boolean;
}

/** Two lists and not `<input type="month">`, which several browsers do not have. */
export function MonthFields(props: MonthFieldsProps) {
  const { month: chosen, setMonth, hasMonths, limits, isNameHidden = false } = props;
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
      <Select
        isField
        isNameHidden={isNameHidden}
        name="年"
        options={years
          .reverse()
          .map((year) => ({ value: String(year), name: withUnit(year, '年') }))}
        value={String(year)}
        onChoose={(value) => choose(Number(value), month)}
      />
      {hasMonths && (
        <Select
          isField
          isNameHidden={isNameHidden}
          name="月"
          options={monthsOf(year).map((month) => ({
            value: String(month),
            name: withUnit(month, '月'),
          }))}
          value={String(month)}
          onChoose={(value) => choose(year, Number(value))}
        />
      )}
    </>
  );
}

function range(from: number, to: number): number[] {
  return Array.from({ length: Math.max(to - from + 1, 0) }, (_, index) => from + index);
}
