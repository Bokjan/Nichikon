import type { ReactNode } from 'react';
import { Link } from 'react-router';
import { energyScale, PERCENT_SCALE } from '../../charts/axis';
import { leftAt, widthOf } from '../../charts/geometry';
import { PlainBars } from '../../charts/PlainBars';
import { Legend } from '../../charts/parts';
import { formatEnergy, formatMonth, NONE, partsOf, withUnit } from '../../format';
import ui from '../../ui/ui.module.css';
import { capacityCourseOf, healthCourseOf } from '../details/capacity';
import { MARKS } from '../notes';
import { PAIR, pairOf, writeKwh } from '../pair';
import { periodOf } from '../period';
import { isMissing, NAMES, type Row } from '../rows';
import charts from './Charts.module.css';
import type { Content } from './content';
import styles from './Report.module.css';
import { hasReport, reportAddress } from './reportPeriod';
import { shareOf } from './statements';

/** What was generated and used in each month of a year, and how much of that was not bought. */
export function Months({ site, limits, rows }: Content) {
  const { series, scale } = pairOf(rows);
  const first = Math.max(
    rows.findIndex(({ isBefore }) => !isBefore),
    0,
  );
  const notes = rows.flatMap(({ date, marks }) =>
    marks.map((mark) => `${NAMES.month.short(date ?? '')}：${MARKS[mark]}`),
  );
  const shareText = (row: Row) => {
    const share = isMissing(row) ? null : shareOf(row);
    return share === null ? NONE : String(share);
  };
  return (
    <section aria-labelledby="months" className={ui.card} data-wide>
      <div className={ui.head}>
        <h2 id="months" className={ui.title}>
          毎月の発電と消費
        </h2>
        <div className={styles.aside}>
          <Legend keys={PAIR} unit="kWh" isOfBars />
        </div>
      </div>
      <div className={charts.bars} aria-hidden="true">
        <PlainBars {...{ series, scale, first }} height={BARS} write={writeKwh} />
      </div>
      <Places rows={rows}>
        {(row) => {
          const month = periodOf('month', row.date ?? '');
          const name = (
            <>
              {partsOf(month.from).month}
              <span className={charts.unit}>月</span>
            </>
          );
          const mark = row.marks.length > 0 && <span className={charts.mark}>＊</span>;
          return hasReport(month, limits) ? (
            <Link
              to={reportAddress(site.id, month)}
              aria-label={`${formatMonth(month.from)}のレポートを表示`}
            >
              <span className={charts.name}>
                {name}
                {mark}
              </span>
            </Link>
          ) : (
            <span>{name}</span>
          );
        }}
      </Places>
      <p className={charts.caption} aria-hidden="true">
        自給率（%）
      </p>
      <div aria-hidden="true">
        <Places rows={rows}>{(row) => <span>{row.isBefore ? '' : shareText(row)}</span>}</Places>
      </div>
      {notes.map((note) => (
        <p key={note} className={styles.note}>
          ＊{note}
        </p>
      ))}
      {/* A table would be as high as its rows, whatever is said of its height. */}
      <div className={ui.hidden}>
        <table>
          <caption>毎月の電力量と自給率</caption>
          <thead>
            <tr>
              <th scope="col">月</th>
              {PAIR.map(({ name }) => (
                <th key={name} scope="col">
                  {name}
                </th>
              ))}
              <th scope="col">自給率</th>
            </tr>
          </thead>
          <tbody>
            {rows
              .filter(({ isBefore }) => !isBefore)
              .map((row) => (
                <tr key={row.date}>
                  <th scope="row">{NAMES.month.short(row.date ?? '')}</th>
                  {PAIR.map(({ name, of }) => (
                    <td key={name}>{withUnit(formatEnergy(of(row.item)), 'kWh')}</td>
                  ))}
                  <td>{withUnit(shareText(row), '%')}</td>
                </tr>
              ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}

/** In rem. */
const [BARS, COURSE] = [11, 5];

/** Something about each month, below its bars. */
function Places({ rows, children }: { rows: readonly Row[]; children: (row: Row) => ReactNode }) {
  return (
    <ul className={charts.places}>
      {rows.map((row, index) => (
        <li
          key={row.date}
          style={{ left: leftAt(index / rows.length), width: widthOf(1 / rows.length) }}
        >
          {children(row)}
        </li>
      ))}
    </ul>
  );
}

const COURSES = [
  {
    name: '放電可能容量の推移',
    unit: 'kWh',
    courseOf: capacityCourseOf,
    factor: 1000,
    scaleOf: (values: readonly (number | null)[]) => energyScale([values]),
    textOf: (value: number | null) => withUnit(formatEnergy(value), 'kWh'),
  },
  {
    name: '電池の健康度の推移',
    unit: '%',
    courseOf: healthCourseOf,
    factor: 1,
    scaleOf: () => PERCENT_SCALE,
    textOf: (value: number | null) => withUnit(value ?? NONE, '%'),
  },
] as const;

/** How the battery has changed in a year, if anybody can see that in the numbers. */
export function Course({ rows }: { rows: readonly Row[] }) {
  const all = COURSES.flatMap(({ courseOf, textOf, ...rest }) => {
    const course = courseOf(rows.map(({ item }) => item));
    const texts = new Set(course?.values.filter((value) => value !== null).map(textOf));
    return course && texts.size > 1 ? [{ ...rest, textOf, course }] : [];
  });
  if (all.length === 0) return null;
  const nameAt = (index: number) => NAMES.month.short(rows[index]?.date ?? '');
  return (
    <div className={charts.courses}>
      {all.map(({ name, unit, factor, scaleOf, textOf, course }) => {
        const { values, first, last, hasOther } = course;
        const textAt = (index: number) => `${nameAt(index)}は${textOf(values[index] ?? null)}`;
        return (
          <div key={name}>
            <h3>
              {name}（{unit}）
            </h3>
            <div className={charts.bars} aria-hidden="true">
              <PlainBars
                series={[
                  { color: '--battery', values: values.map((value) => value && value / factor) },
                ]}
                scale={scaleOf(values)}
                first={first}
                height={COURSE}
                write={String}
              />
              <Places rows={rows}>{({ date }) => <span>{Number(date?.slice(5, 7))}</span>}</Places>
            </div>
            <p className={styles.note}>
              {textAt(first)}、{textAt(last)}でした。{hasOther && '途中で機器を交換しています。'}
            </p>
          </div>
        );
      })}
    </div>
  );
}
