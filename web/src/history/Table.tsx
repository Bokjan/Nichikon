import { memo, type RefObject, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router';
import type { EnergyItem, Power, Site } from '../api/client';
import { AMOUNTS } from '../energy/columns';
import { limitsOf, timeAt } from '../energy/power';
import type { Part } from '../energy/update';
import {
  formatEnergy,
  formatMinute,
  formatPercent,
  knowsZone,
  partsOf,
  tight,
  withUnit,
} from '../format';
import ui from '../ui/ui.module.css';
import { useAddress } from './address';
import { MARKS, type Mark, shortMomentText } from './notes';
import { KINDS, type Limits, type Period } from './period';
import { addressBehind, NAMES, rowsOf } from './rows';
import styles from './Table.module.css';
import type { PeriodData } from './usePeriod';

const HEADINGS = {
  hour: { title: `${withUnit(1, '時間')}ごとの電力量`, name: '時刻' },
  day: { title: `${withUnit(1, '日')}ごとの電力量`, name: '日' },
  month: { title: `${withUnit(1, 'か月')}ごとの電力量`, name: '月' },
  year: { title: `${withUnit(1, '年')}ごとの電力量`, name: '年' },
};

interface SectionProps {
  data: PeriodData;
  site: Site;
  limits: Limits;
}

/** The table of the period, or why it is not there. */
export const Rows = memo(function Rows({ data, site, limits }: SectionProps) {
  const { period, items, power } = data;
  const { value, time, asOf } = items;
  return (
    <section aria-labelledby="rows">
      <div className={ui.head}>
        <h2 id="rows" className={ui.title}>
          {HEADINGS[KINDS[period.kind].unit].title}
        </h2>
        {asOf !== null && (
          <p className={ui.remark}>{shortMomentText(asOf, site.timezone, period)}&nbsp;時点</p>
        )}
      </div>
      {value && time !== null ? (
        <Table items={value} asked={time} power={power} {...{ period, site, limits }} />
      ) : (
        <p className={styles.empty}>
          {items.hasFailed
            ? '電力量の表を取得できません。自動でもう一度試します。'
            : '読み込んでいます…'}
        </p>
      )}
    </section>
  );
});

interface Props {
  items: readonly EnergyItem[];
  /** When they were fetched. */
  asked: number;
  /**
   * Of the same period. Has the charge at the end of each day, which the energy has for hours only. `null` if
   * that is not shown, because it says little about so long a time.
   */
  power: Part<Power> | null;
  period: Period;
  site: Site;
  limits: Limits;
}

/**
 * The energy of each hour of a day, of each day of a week or a month, and so on. It is also how those who
 * cannot see the charts learn what happened.
 */
function Table({ items, asked, power, period, site, limits }: Props) {
  const { unit } = KINDS[period.kind];
  const isByHour = unit === 'hour';
  const rows = rowsOf(period, items, asked, limits.first);
  // Numbered in the order in which they come.
  const used = [...new Set(rows.flatMap(({ marks }) => marks))];
  const hours = isByHour ? hourNames(items, site.timezone) : [];
  // From 1000 kWh on, as in a year.
  const isLong = rows.some(({ item }) =>
    AMOUNTS.some(({ of }) => formatEnergy(of(item)).length > 5),
  );
  const frame = useRef<HTMLElement>(null);
  const isWide = useOverflow(frame);
  return (
    <>
      <p id="units" className={styles.units}>
        単位は kWh{power && '、残量は %'}。
        {power &&
          `残量は、${isByHour ? `その ${withUnit(1, '時間')}` : 'その日'}の最後の測定値です。`}
      </p>
      {/* Fits into 320 px, but not with text that is much larger. Then it can be scrolled with the keyboard. */}
      <section
        ref={frame}
        className={styles.frame}
        aria-label="電力量の表"
        data-wide={isWide || undefined}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: see above
        tabIndex={0}
      >
        <table
          className={styles.table}
          aria-labelledby="rows"
          aria-describedby="units"
          data-long={isLong || undefined}
        >
          <thead>
            <tr>
              <th scope="col">{HEADINGS[unit].name}</th>
              {AMOUNTS.map(({ place, name }) => (
                <th key={name} scope="col" data-place={place}>
                  {name}
                </th>
              ))}
              {power && (
                <th scope="col" data-place="battery">
                  残量
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {rows.map(({ item, date, marks, isOpen }, index) => {
              const { start, end } = limitsOf(item);
              const charge = isByHour
                ? item.soc_last
                : power?.value
                  ? lastCharge(power.value, start, end)
                  : null;
              return (
                <tr key={item.start}>
                  <th scope="row">
                    {unit === 'hour' || date === null ? (
                      hours[index]
                    ) : (
                      <RowName {...{ unit, date, period, site, limits }} />
                    )}
                    <span className={styles.special}>
                      <Marks marks={marks} used={used} />
                      {isOpen && <span className={styles.open}>途中</span>}
                    </span>
                  </th>
                  {AMOUNTS.map(({ name, of }) => {
                    const text = formatEnergy(of(item));
                    return (
                      <td key={name} data-zero={Number(text) === 0 || undefined}>
                        {text}
                      </td>
                    );
                  })}
                  {power && <td>{formatPercent(charge)}</td>}
                </tr>
              );
            })}
          </tbody>
        </table>
      </section>
      {used.map((mark, index) => (
        <p key={mark} className={styles.note}>
          ＊{index + 1}&nbsp;{MARKS[mark]}
        </p>
      ))}
    </>
  );
}

interface RowNameProps {
  unit: 'day' | 'month' | 'year';
  date: string;
  period: Period;
  site: Site;
  limits: Limits;
}

/** The name of a day, month or year, which leads to its own screen. */
function RowName({ unit, date, period, site, limits }: RowNameProps) {
  const { short, full } = NAMES[unit];
  const address = addressBehind(period, date, useAddress(site), limits);
  const text =
    unit === 'day' ? `${partsOf(date).day}（${partsOf(date).weekdayName}）` : short(date);
  if (address === null) return text;
  return (
    <Link to={address} aria-label={full(date)}>
      {text}
    </Link>
  );
}

/** Whether something is wider than the room that it has. */
function useOverflow(frame: RefObject<HTMLElement | null>): boolean {
  const [isWide, setWide] = useState(false);
  useEffect(() => {
    const element = frame.current;
    const content = element?.firstElementChild;
    if (!element || !content) return;
    const observer = new ResizeObserver(() => setWide(content.scrollWidth > element.clientWidth));
    observer.observe(element);
    observer.observe(content);
    return () => observer.disconnect();
  }, [frame]);
  return isWide;
}

function Marks({ marks, used }: { marks: readonly Mark[]; used: readonly Mark[] }) {
  return marks.map((mark) => (
    <sup key={mark} className={styles.mark}>
      ＊{used.indexOf(mark) + 1}
    </sup>
  ));
}

/** The charge at the last reading in some time. */
function lastCharge(power: Power, start: number, end: number): number | null {
  for (let index = power.soc_percent.length - 1; index >= 0; index--) {
    const time = timeAt(power, index);
    if (time < start) return null;
    const charge = power.soc_percent[index] ?? null;
    if (time < end && charge !== null) return charge;
  }
  return null;
}

/** 0時, 1時, … One that comes twice, because the clocks go back, says so. */
export function hourNames(items: readonly EnergyItem[], timeZone: string): string[] {
  const times = items.map(({ start }) => formatMinute(start, timeZone));
  // They are not those of the home, and marked as such.
  if (!knowsZone(timeZone)) return times;
  return times.map((time, index) => {
    // Where the clocks change by half an hour, one also begins in the middle of an hour.
    const name = time.endsWith(':00') ? tight(Number.parseInt(time, 10), '時') : time;
    return times.indexOf(time) < index ? `${name}（${withUnit(2, '回目')}）` : name;
  });
}
