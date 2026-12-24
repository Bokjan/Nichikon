import { memo, useMemo } from 'react';
import { Link, useNavigate } from 'react-router';
import type { EnergyItem, Site } from '../api/client';
import { energyScale, signedEnergyScale } from '../charts/axis';
import { BarStack, type BarsOf } from '../charts/BarStack';
import { leftAt, PLOT, WIDE_LEFT, widthOf } from '../charts/geometry';
import { inWords, NoCharts, Readout, stackHeight, type Row as Value } from '../charts/parts';
import { AMOUNTS } from '../energy/columns';
import { formatEnergy, partsOf, withUnit } from '../format';
import styles from './Bars.module.css';
import { Frame } from './Frame';
import { MARKS, type Mark } from './notes';
import { dateOf, KINDS, type Limits, type Period } from './period';
import { addressBehind, firstShown, isMissing, NAMES, namesOf, type Row, rowsOf } from './rows';
import type { PeriodData } from './usePeriod';

/** Heights in rem. */
const HEIGHTS = [11, 8.5, 8.5] as const;
const HEIGHT = stackHeight(HEIGHTS);

/** What differs between days, months and years. */
const UNITS = {
  day: { each: '1 日', it: '日', page: 7, left: PLOT.left },
  month: { each: '1 か月', it: '月', page: 3, left: WIDE_LEFT },
  year: { each: '1 年', it: '年', page: 5, left: WIDE_LEFT },
} as const;

interface SectionProps {
  data: PeriodData;
  /** The period before, for as long as the bars of this one are not there. */
  picture: PeriodData | null;
  site: Site;
  limits: Limits;
}

/** The energy of each day, month or year of a period as bars, or why they are not there. */
export const BarCourse = memo(function BarCourse({ data, picture, site, limits }: SectionProps) {
  const { period, items } = data;
  const { value, asOf, hasFailed } = items;
  const drawn = value === null ? (hasFailed ? null : picture) : data;
  const { each, it } = UNITS[unitOf(period)];
  return (
    <Frame
      {...{ period, asOf, site, hasFailed }}
      height={HEIGHT}
      remark={`${each}ごと`}
      bar={
        <p className={styles.hint}>
          <span className={styles.mouse}>クリックでその{it}を表示</span>
          <span className={styles.touch}>押すと、値とその{it}への入り口を表示</span>
        </p>
      }
      isPicture={value === null}
    >
      {drawn?.items.value && drawn.items.time !== null && (
        <Bars
          period={drawn.period}
          items={drawn.items.value}
          asked={drawn.items.time}
          {...{ site, limits }}
        />
      )}
    </Frame>
  );
});

function unitOf(period: Period) {
  const { unit } = KINDS[period.kind];
  // Those of a day are not drawn as bars.
  return unit === 'hour' ? 'day' : unit;
}

interface Props {
  period: Period;
  items: readonly EnergyItem[];
  /** When they were fetched. */
  asked: number;
  site: Site;
  limits: Limits;
}

function Bars({ period, items, asked, site, limits }: Props) {
  const navigate = useNavigate();
  const unit = unitOf(period);
  const { it, page, left } = UNITS[unit];
  const { full } = NAMES[unit];
  const rows = rowsOf(period, items, asked, limits.first);
  // Only something new may draw the bars again, and neither the finger that slides over them nor an answer
  // that says the same as the one before.
  const charts = useMemo(() => chartsOf(items.slice(firstShown(period, items))), [period, items]);
  const dates = useMemo(() => datesOf(period, items), [period, items]);
  const lines = useMemo(
    () => (unit === 'day' ? dates.flatMap((date, index) => (isMonday(date) ? [index] : [])) : []),
    [unit, dates],
  );
  if (rows.every(isMissing)) {
    return <NoCharts text={`${KINDS[period.kind].self}の電力量は分かりません。`} height={HEIGHT} />;
  }
  const count = dates.length;
  const addressAt = (index: number) => {
    const date = dates[index];
    return date === undefined ? null : addressBehind(period, date, site.id, limits);
  };
  const titleAt = (index: number) => {
    const { isOpen = false } = rows[index] ?? {};
    return `${full(dates[index] ?? '')}${isOpen ? '（途中）' : ''}`;
  };
  const valuesAt = (index: number): Value[] => {
    const row = rows[index];
    if (!row || isMissing(row)) return [];
    return AMOUNTS.map(({ place, name, of }) => ({
      place,
      name,
      value: withUnit(formatEnergy(of(row.item)), 'kWh'),
    }));
  };
  const remarksAt = (index: number) => {
    const row = rows[index];
    if (!row || isMissing(row)) return ['測定値がありません。'];
    return row.marks.map((mark) => `＊${MARKS[mark]}`);
  };
  return (
    <>
      <p className={styles.hidden}>{summaryOf(rows, unit)}</p>
      <BarStack
        {...{ charts, count, lines, left, page }}
        last={rows.length - 1}
        present={rows.length < count ? rows.length : null}
        label={`${it}ごとの値`}
        help={`矢印キーで${it}を選びます。Enter キーでその${it}を表示します。`}
        describe={(index) =>
          [titleAt(index), ...valuesAt(index).map(inWords), ...remarksAt(index)].join('、')
        }
        readout={(index, isHeld) => {
          const address = addressAt(index);
          return (
            <>
              <Readout time={titleAt(index)} rows={valuesAt(index)} isOfBars />
              {remarksAt(index).map((remark) => (
                <p key={remark} className={styles.remark}>
                  {remark}
                </p>
              ))}
              {isHeld && address !== null && (
                // The keyboard has Enter, and the table has links for everybody.
                <Link to={address} tabIndex={-1} className={styles.behind}>
                  この{it}を表示
                </Link>
              )}
            </>
          );
        }}
        open={(index) => {
          const address = addressAt(index);
          if (address !== null) void navigate(address);
        }}
      />
      <Labels {...{ period, rows, dates, site, limits, left }} />
      <Remarks {...{ rows, unit }} />
    </>
  );
}

function chartsOf(items: readonly EnergyItem[]): BarsOf[] {
  // What the house uses is calculated, and can be negative by a few Wh.
  const of = (get: (item: EnergyItem) => number | null) =>
    items.map((item) => {
      const value = get(item);
      return value === null ? null : Math.max(value, 0);
    });
  const inKwh = (values: readonly (number | null)[]) =>
    values.map((value) => value && value / 1000);
  const [solar, house] = [of((item) => item.pv_wh), of((item) => item.house_wh)];
  const [sold, bought] = [of((item) => item.sold_wh), of((item) => item.bought_wh)];
  const [charged, discharged] = [of((item) => item.charged_wh), of((item) => item.discharged_wh)];
  return [
    {
      keys: [
        { place: 'solar', name: '発電' },
        { place: 'house', name: '消費' },
      ],
      unit: 'kWh',
      height: HEIGHTS[0],
      series: [
        { color: '--solar', values: inKwh(solar) },
        { color: '--house', values: inKwh(house) },
      ],
      scale: energyScale([solar, house]),
    },
    {
      keys: [{ place: 'grid', name: '上が売電、下が買電' }],
      unit: 'kWh',
      height: HEIGHTS[1],
      series: [
        { color: '--grid', values: inKwh(sold), side: 'up' },
        { color: '--grid', values: inKwh(bought), side: 'down' },
      ],
      scale: signedEnergyScale(sold, bought),
    },
    {
      keys: [{ place: 'battery', name: '上が充電、下が放電' }],
      unit: 'kWh',
      height: HEIGHTS[2],
      series: [
        { color: '--battery', values: inKwh(charged), side: 'up' },
        { color: '--battery', values: inKwh(discharged), side: 'down' },
      ],
      scale: signedEnergyScale(charged, discharged),
    },
  ];
}

/** The days, months or years on the axis, also those to come. Of all of the time, there are no others. */
function datesOf(period: Period, items: readonly EnergyItem[]): string[] {
  const dates: string[] = [];
  for (let index = firstShown(period, items); ; index++) {
    const date = dateOf(period, index);
    const isOver = period.kind === 'all' ? index >= items.length : date >= period.to;
    if (isOver) return dates;
    dates.push(date);
  }
}

const isMonday = (date: string) => partsOf(date).weekday === 1;

/** The bars in words, for those who cannot see them. */
function summaryOf(rows: readonly Row[], unit: keyof typeof UNITS): string {
  const { each, it } = UNITS[unit];
  const name = (row: Row | undefined) => NAMES[unit].full(row?.date ?? '');
  const highest = AMOUNTS.map(({ name: what, of }) => {
    const known = rows.filter(({ item }) => of(item) !== null);
    if (known.length === 0) return '';
    const most = known.reduce((a, b) => ((of(b.item) ?? 0) > (of(a.item) ?? 0) ? b : a));
    return `${what}は最大 ${formatEnergy(of(most.item))} kWh（${name(most)}）。`;
  });
  const missing = namesOf(rows, unit, isMissing);
  return [
    `${name(rows[0])} から ${name(rows.at(-1))} までの、${each}ごとの電力量。`,
    ...highest,
    missing && `測定値がない${it}があります（${missing}）。`,
  ].join('');
}

interface LabelsProps {
  period: Period;
  rows: readonly Row[];
  dates: readonly string[];
  site: Site;
  limits: Limits;
  left: number;
}

/**
 * The days, months or years below the bars. Each leads to its own screen. Where there is no room for all,
 * only some of them are written, by their `data-level`. A mark says that there is something to know.
 */
function Labels({ period, rows, dates, site, limits, left }: LabelsProps) {
  const unit = unitOf(period);
  const count = dates.length;
  return (
    <ol
      className={styles.labels}
      data-unit={unit}
      aria-label={`${KINDS[period.kind].self}の${UNITS[unit].it}`}
    >
      {dates.map((date, index) => {
        const { day, month, year, weekdayName } = partsOf(date);
        const address = addressBehind(period, date, site.id, limits);
        const { marks = [], isOpen = false } = rows[index] ?? {};
        const text = {
          day: (
            <>
              <span className={styles.number}>
                {day}
                {/* Beside each other, the weekdays explain themselves. A single 月 would be a month. */}
                <span className={styles.few}>日</span>
              </span>
              <span className={styles.all}>{weekdayName}</span>
            </>
          ),
          month: (
            <span className={styles.number}>
              {month}
              <span className={styles.suffix}>月</span>
            </span>
          ),
          year: (
            <span className={styles.number}>
              {year}
              <span className={styles.suffix}>年</span>
            </span>
          ),
        }[unit];
        return (
          <li
            key={date}
            style={{ left: leftAt(index / count, left), width: widthOf(1 / count, left) }}
            data-level={levelOf(unit, date, index, count)}
          >
            {(marks.length > 0 || isOpen) && (
              <span className={styles.mark} data-open={isOpen || undefined} aria-hidden="true">
                {marks.length > 0 && '＊'}
                {isOpen && '途中'}
              </span>
            )}
            {address !== null ? (
              <Link to={address} aria-label={`${NAMES[unit].full(date)}を表示`}>
                {text}
              </Link>
            ) : (
              <span className={styles.future}>{text}</span>
            )}
          </li>
        );
      })}
    </ol>
  );
}

/** So many years fit beside each other on the smallest phones. */
const MOST_YEARS = 6;

/** 0 if it is always written, 1 if it needs some room, and 2 if it needs much of it. */
function levelOf(unit: keyof typeof UNITS, date: string, index: number, count: number): 0 | 1 | 2 {
  switch (unit) {
    case 'day':
      // Where the lines are.
      return isMonday(date) ? 0 : 2;
    case 'month':
      return index % 3 === 0 ? 0 : 1;
    case 'year':
      return (count - 1 - index) % Math.ceil(count / MOST_YEARS) === 0 ? 0 : 2;
  }
}

/** What the marks mean, and where there is nothing. On a wide screen, the table below says the first. */
function Remarks({ rows, unit }: { rows: readonly Row[]; unit: keyof typeof UNITS }) {
  const missing = namesOf(rows, unit, isMissing);
  const used = [...new Set(rows.flatMap(({ marks }) => marks))];
  const namesWith = (mark: Mark) => namesOf(rows, unit, ({ marks }) => marks.includes(mark));
  return (
    <>
      {missing && (
        <p className={styles.note}>
          <span className={styles.missing} aria-hidden="true" />
          {missing}：測定値がありません。
        </p>
      )}
      {used.map((mark) => (
        <p key={mark} className={`${styles.note} ${styles.marked}`}>
          ＊{namesWith(mark)}：{MARKS[mark]}
        </p>
      ))}
    </>
  );
}
