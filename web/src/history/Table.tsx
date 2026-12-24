import { memo } from 'react';
import { Link } from 'react-router';
import type { EnergyItem, Power, Site } from '../api/client';
import { limitsOf, timeAt } from '../energy/power';
import {
  addDays,
  formatDay,
  formatEnergy,
  formatMinute,
  formatPercent,
  knowsZone,
  partsOf,
} from '../format';
import { MARKS, type Mark, marksOf, shortMomentText } from './notes';
import { addressOf, KINDS, type Period } from './period';
import styles from './Table.module.css';
import type { PeriodData } from './usePeriod';

const COLUMNS = [
  { place: 'solar', name: '発電', of: (item: EnergyItem) => item.pv_wh },
  { place: 'house', name: '消費', of: (item: EnergyItem) => item.house_wh },
  { place: 'grid', name: '買電', of: (item: EnergyItem) => item.bought_wh },
  { place: 'grid', name: '売電', of: (item: EnergyItem) => item.sold_wh },
  { place: 'battery', name: '充電', of: (item: EnergyItem) => item.charged_wh },
  { place: 'battery', name: '放電', of: (item: EnergyItem) => item.discharged_wh },
] as const;

interface SectionProps {
  data: PeriodData;
  site: Site;
}

/** The table of the period, or why it is not there. */
export const Rows = memo(function Rows({ data, site }: SectionProps) {
  const { period, items, power } = data;
  const { value, time, asOf } = items;
  const isByHour = KINDS[period.kind].unit === 'hour';
  return (
    <section aria-labelledby="rows">
      <div className={styles.titles}>
        <h2 id="rows" className={styles.title}>
          {isByHour ? '1 時間ごとの電力量' : '1 日ごとの電力量'}
        </h2>
        {asOf !== null && (
          <p className={styles.remark}>{shortMomentText(asOf, site.timezone, period)} 時点</p>
        )}
      </div>
      {value && time !== null ? (
        <Table items={value} asked={time} power={power.value} {...{ period, site }} />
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
  /** Of the same period. Has the charge at the end of each day, which the energy has for hours only. */
  power: Power | null;
  period: Period;
  site: Site;
}

/**
 * The energy of each hour of a day, or of each day of a week. It is also how those who cannot see the
 * charts learn what happened.
 */
function Table({ items, asked, power, period, site }: Props) {
  const isByHour = KINDS[period.kind].unit === 'hour';
  const marks = marksOf(items, asked);
  // Numbered in the order in which they come.
  const used = [...new Set(marks.flat())];
  const names = isByHour ? hourNames(items, site.timezone) : [];
  return (
    <>
      <p id="units" className={styles.units}>
        単位は kWh、残量は %。残量は、{isByHour ? 'その 1 時間' : 'その日'}の最後の測定の値です。
      </p>
      {/* Fits into 320 px, but not with text that is much larger. Then it can be scrolled with the keyboard. */}
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: see above */}
      <section className={styles.frame} aria-label="電力量の表" tabIndex={0}>
        <table className={styles.table} aria-labelledby="rows" aria-describedby="units">
          <thead>
            <tr>
              <th scope="col">{isByHour ? '時刻' : '日'}</th>
              {COLUMNS.map(({ place, name }) => (
                <th key={name} scope="col" data-place={place}>
                  {name}
                </th>
              ))}
              <th scope="col" data-place="battery">
                残量
              </th>
            </tr>
          </thead>
          <tbody>
            {items.map((item, index) => {
              const { start, end } = limitsOf(item);
              const date = addDays(period.from, index);
              const charge = isByHour ? item.soc_last : power && lastCharge(power, start, end);
              return (
                <tr key={item.start}>
                  <th scope="row">
                    {isByHour ? (
                      names[index]
                    ) : (
                      <Link
                        to={addressOf(site.id, { kind: 'day', date })}
                        aria-label={formatDay(date)}
                      >
                        {partsOf(date).day}（{partsOf(date).weekdayName}）
                      </Link>
                    )}
                    <span className={styles.special}>
                      <Marks marks={marks[index] ?? []} used={used} />
                      {asked < end && <span className={styles.open}>途中</span>}
                    </span>
                  </th>
                  {COLUMNS.map(({ name, of }) => {
                    const text = formatEnergy(of(item));
                    return (
                      <td key={name} data-zero={Number(text) === 0 || undefined}>
                        {text}
                      </td>
                    );
                  })}
                  <td>{formatPercent(charge)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </section>
      {used.map((mark, index) => (
        <p key={mark} className={styles.note}>
          ＊{index + 1} {MARKS[mark]}
        </p>
      ))}
    </>
  );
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
    const name = time.endsWith(':00') ? `${Number.parseInt(time, 10)}時` : time;
    return times.indexOf(time) < index ? `${name}（2 回目）` : name;
  });
}
