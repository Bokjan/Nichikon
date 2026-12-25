import { Link } from 'react-router';
import { formatDay, formatEnergy, NONE, partsOf, withUnit } from '../../format';
import ui from '../../ui/ui.module.css';
import { isNothing, sizeOf, stepOf } from '../details/heat';
import { MARKS } from '../notes';
import { addressOf, KINDS } from '../period';
import type { Row } from '../rows';
import { type Content, choiceOf } from './content';
import own from './MonthCalendar.module.css';
import styles from './Report.module.css';
import { isKnown, isMostlyOwn, MOSTLY_PERCENT } from './statements';

/** From Monday on. */
const WEEKDAYS = ['月', '火', '水', '木', '金', '土', '日'];
const WEEK = WEEKDAYS.length;

const MOSTLY = `自給率${withUnit(MOSTLY_PERCENT, '%以上')}`;

/** How much was generated on each day. The colour says the same as the number in it. */
export function MonthCalendar({ site, period, rows }: Content) {
  const known = rows.filter(isKnown).flatMap(({ item }) => item.pv_wh ?? []);
  const size = sizeOf(known.filter((value) => !isNothing(value)));
  /** Days of the month before in the first week. */
  const before = (partsOf(KINDS.month.from(period.from)).weekday + WEEK - 1) % WEEK;
  const cells: (Row | null)[] = [...new Array<null>(before).fill(null), ...rows];
  while (cells.length % WEEK !== 0) cells.push(null);
  const weeks = Array.from({ length: cells.length / WEEK }, (_, week) =>
    cells.slice(week * WEEK, (week + 1) * WEEK),
  );
  const isUnsure = (row: Row) => !row.isBefore && !isKnown(row);
  return (
    <section aria-labelledby="calendar" className={ui.card}>
      <div className={ui.head}>
        <h2 id="calendar" className={ui.title}>
          毎日の発電
        </h2>
        <p className={`${ui.remark} ${styles.aside}`}>
          <span>kWh</span>
          <span>
            <span className={`${own.dot} ${own.key}`} aria-hidden="true" />
            {MOSTLY}
          </span>
        </p>
      </div>
      <table className={own.calendar}>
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
          {weeks.map((week, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: that is what they are
            <tr key={index}>
              {week.map((row, day) => (
                <td key={WEEKDAYS[day]}>
                  {row && (
                    <Day
                      row={row}
                      size={size}
                      to={addressOf(site.id, choiceOf(row.date ?? '', 'day'))}
                    />
                  )}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
      {rows.some(isUnsure) && (
        <p className={styles.note}>
          <span className={own.unsure} aria-hidden="true" />
          電力量が正確に分からない日です。測定の途切れなどにより、その日の分が一部欠けているか、ほかの日の分が含まれています。
        </p>
      )}
    </section>
  );
}

function Day({ row, size, to }: { row: Row; size: number; to: string }) {
  const { item, date, marks, isBefore } = row;
  const { day } = partsOf(date ?? '');
  // Nothing was missing then: nobody measured yet.
  if (isBefore) return <span className={own.day}>{day}</span>;
  const { pv_wh: amount } = item;
  const isSure = isKnown(row) && amount !== null;
  const isMostly = isSure && isMostlyOwn(row);
  const words = [
    formatDay(date ?? ''),
    amount === null ? '測定値がありません' : `発電${withUnit(formatEnergy(amount), 'kWh')}`,
    ...(isMostly ? [MOSTLY] : []),
  ];
  const why = marks.map((mark) => MARKS[mark]).join('');
  return (
    <Link
      to={to}
      className={own.day}
      data-step={isSure ? stepOf(amount, size) : undefined}
      data-unsure={!isSure || undefined}
      aria-label={`${words.join('、')}。${why}`}
    >
      <span className={own.date}>
        {day}
        {isMostly && <span className={own.dot} />}
      </span>
      <span>{amount === null ? NONE : formatEnergy(amount)}</span>
    </Link>
  );
}
