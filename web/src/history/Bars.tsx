import { memo, useMemo } from 'react';
import { Link, useNavigate } from 'react-router';
import type { EnergyItem, Periods, Site } from '../api/client';
import { energyScale, signedEnergyScale } from '../charts/axis';
import { BarStack, type BarsOf } from '../charts/BarStack';
import { leftAt, PLOT, WIDE_LEFT, widthOf } from '../charts/geometry';
import type { Series } from '../charts/option';
import {
  inWords,
  type Key,
  NoCharts,
  Remarks as Notes,
  Readout,
  roomFor,
  stackHeight,
  type Row as Value,
} from '../charts/parts';
import { AMOUNTS } from '../energy/columns';
import { BOTH_WAYS } from '../energy/curves';
import type { Part } from '../energy/update';
import { formatEnergy, NONE, partsOf, tight, withUnit } from '../format';
import ui from '../ui/ui.module.css';
import { useAddress } from './address';
import styles from './Bars.module.css';
import { nameOf, paleName, yearText } from './compare';
import { EventNotes, lackingIn } from './EventNotes';
import { eventsOf, NO_EVENTS, notesOnBars, onBarAxis, wordsOf } from './events';
import { Frame } from './Frame';
import { fitting, type Weighed } from './fit';
import { gapNotes } from './gaps';
import { hasEnergy, includesGap, MARKS } from './notes';
import { dateOf, KINDS, type Limits, type Period } from './period';
import { addressBehind, firstShown, isMissing, NAMES, namesOf, type Row, rowsOf } from './rows';
import { type ComparisonData, hasOther, type PeriodData } from './usePeriod';

/** Heights in rem. */
const HEIGHTS = [11, 8.5, 8.5] as const;
/** Beside another period, generation and consumption have a chart each: on a phone, 31 days have no room for four
 * bars each. */
const COMPARED_HEIGHTS = [8.5, 8.5, 8.5, 8.5] as const;

/** What differs between days, months and years. */
const UNITS = {
  day: { each: withUnit(1, '日'), all: withUnit(1, '日分'), it: '日', page: 7, left: PLOT.left },
  month: {
    each: withUnit(1, 'か月'),
    all: withUnit(1, 'か月分'),
    it: '月',
    page: 3,
    left: WIDE_LEFT,
  },
  year: { each: withUnit(1, '年'), all: withUnit(1, '年分'), it: '年', page: 5, left: WIDE_LEFT },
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
  const height = stackHeight(hasOther(data) ? COMPARED_HEIGHTS : HEIGHTS);
  return (
    <Frame
      {...{ period, asOf, site, hasFailed, height }}
      remark={`${each}ごと`}
      bar={
        <p className={styles.hint}>
          <span className={styles.mouse}>クリックでその{it}を表示</span>
          <span className={styles.touch}>押すと、値とその{it}へのリンクを表示</span>
        </p>
      }
      isPicture={value === null}
    >
      {drawn?.items.value && drawn.items.time !== null && (
        <Bars
          period={drawn.period}
          items={drawn.items.value}
          asked={drawn.items.time}
          events={drawn.events}
          comparison={drawn.comparison}
          {...{ height, site, limits }}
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
  events: Part<Periods> | null;
  comparison: ComparisonData | null;
  height: number;
  site: Site;
  limits: Limits;
}

function Bars(props: Props) {
  const { period, items, asked, comparison, height, site, limits } = props;
  const { timezone: timeZone } = site;
  const addressOf = useAddress(site);
  const navigate = useNavigate();
  const unit = unitOf(period);
  const { it, page, left } = UNITS[unit];
  const { full } = NAMES[unit];
  const rows = rowsOf(period, items, asked, limits.first);
  // Only something new may draw the bars again, and neither the finger that slides over them nor an answer
  // that says the same as the one before.
  const isOpen = rows.at(-1)?.isOpen ?? false;
  const other = comparison?.other && !comparison.isBefore ? comparison.other : null;
  const compare = comparison?.compare ?? null;
  const others = comparison?.items?.value ?? null;
  const otherAsked = comparison?.items?.time ?? null;
  const otherRows = useMemo(
    () =>
      other && others && otherAsked !== null ? rowsOf(other, others, otherAsked, limits.first) : [],
    [other, others, otherAsked, limits.first],
  );
  const dates = useMemo(() => datesOf(period, items), [period, items]);
  const label = other && compare ? paleName(other, period, compare) : null;
  const charts = useMemo(() => {
    const shown = items.slice(firstShown(period, items));
    if (label === null) return chartsOf(shown, isOpen);
    // The other month can be longer.
    return comparedChartsOf(shown, isOpen, (others ?? []).slice(0, dates.length), label);
  }, [period, items, isOpen, label, others, dates]);
  const marked = props.events?.value ?? null;
  const markedAt = props.events?.time ?? 0;
  const events = useMemo(
    () => (marked ? eventsOf(marked, markedAt) : NO_EVENTS),
    [marked, markedAt],
  );
  const lanes = onBarAxis(events, rows);
  const otherName = other && compare ? nameOf(period.kind, compare) : undefined;
  const lines = useMemo(
    () => (unit === 'day' ? dates.flatMap((date, index) => (isMonday(date) ? [index] : [])) : []),
    [unit, dates],
  );
  if (!rows.some(({ item }) => hasEnergy(item))) {
    return <NoCharts text={`${KINDS[period.kind].self}の電力量は分かりません。`} height={height} />;
  }
  const count = dates.length;
  const addressAt = (index: number) => {
    const date = dates[index];
    return date === undefined ? null : addressBehind(period, date, addressOf, limits);
  };
  const titleAt = (index: number) => {
    const { isOpen = false } = rows[index] ?? {};
    return `${full(dates[index] ?? '')}${isOpen ? '（途中）' : ''}`;
  };
  /** What the other period has at the same place. */
  const otherAt = (index: number) => {
    const row = otherRows[index];
    return row && hasEnergy(row.item) ? row : undefined;
  };
  const valuesAt = (index: number): Value[] => {
    const row = rows[index];
    const isKnown = row !== undefined && !isMissing(row);
    const theirs = otherAt(index);
    if (!isKnown && !theirs) return [];
    return AMOUNTS.map(({ place, name, of }) => ({
      place,
      name,
      value: isKnown ? withUnit(formatEnergy(of(row.item)), 'kWh') : NONE,
      ...(theirs && { other: withUnit(formatEnergy(of(theirs.item)), 'kWh') }),
    }));
  };
  const otherTimeAt = (index: number) => {
    if (!other || !others) return undefined;
    const date = dateOf(other, index);
    if (date >= other.to) return `${otherName}に${dayNumber(dates[index])}はありません。`;
    const year = unit === 'day' ? yearText(date, dates[index] ?? '') : '';
    // Beside a day that has only begun, all of another one looks like a lot.
    const all = rows[index]?.isOpen ? `（${UNITS[unit].all}）` : '';
    return `${otherName}：${year}${full(date)}${otherAt(index) ? all : '（測定値なし）'}`;
  };
  const canOpen = (index: number) => addressAt(index) !== null;
  const remarksAt = (index: number) => {
    const row = rows[index];
    const theirs = (otherAt(index)?.marks ?? []).map((mark) => `${otherName}：${MARKS[mark]}`);
    // Still to come. Only the other period has something there.
    if (!row) return theirs;
    const words = wordsOf(events, row, period, timeZone);
    if (isMissing(row)) return ['測定値がありません。', ...theirs, ...words];
    return [...row.marks.map((mark) => `＊${MARKS[mark]}`), ...theirs, ...words];
  };
  // The days to come have something to compare with.
  const last = others ? Math.max(Math.min(others.length, count), rows.length) - 1 : rows.length - 1;
  const readingAt = (index: number) => ({
    time: titleAt(index),
    rows: valuesAt(index),
    otherTime: otherTimeAt(index),
  });
  const room = roomFor(Array.from({ length: last + 1 }, (_, index) => readingAt(index)));
  return (
    <>
      <p className={ui.hidden}>
        {summaryOf(rows, unit)}
        {label !== null && `${label}の値も並べて表示しています。`}
      </p>
      <BarStack
        {...{ charts, count, lines, left, page, lanes, last }}
        axis={`${period.kind} ${period.from}`}
        first={Math.max(
          rows.findIndex(({ isBefore }) => !isBefore),
          0,
        )}
        usual={rows.length - 1}
        present={rows.length < count ? rows.length : null}
        label={`${it}ごとの値`}
        help={`矢印キーで${it}を選びます。Enter キーでその${it}を表示します。`}
        describe={(index) =>
          [
            titleAt(index),
            ...valuesAt(index).map((row) => inWords(row, otherName)),
            ...remarksAt(index),
            otherTimeAt(index),
          ]
            .filter(Boolean)
            .join('、')
        }
        readout={(index, isHeld) => {
          const address = addressAt(index);
          return (
            <>
              <Readout {...readingAt(index)} room={room} isOfBars />
              <Notes texts={remarksAt(index)} />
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
        canOpen={canOpen}
      />
      <Labels {...{ period, rows, dates, site, limits, left }} />
      <Remarks {...{ period, rows }} />
      <EventNotes
        notes={notesOnBars(events, rows, unit)}
        // The remarks say on which days.
        hasMissing={false}
        truncated={marked?.truncated ?? []}
        lacking={lackingIn(props.events, comparison?.items ?? null, otherName)}
      />
    </>
  );
}

/** 「31日」 */
const dayNumber = (date = '') => tight(partsOf(date).day, '日');

type Values = readonly (number | null)[];

/** What the house uses is calculated, and can be negative by a few Wh. */
const amountsOf = (items: readonly EnergyItem[], of: (item: EnergyItem) => number | null) =>
  items.map((item) => {
    const value = of(item);
    return value === null ? null : Math.max(value, 0);
  });

const inKwh = (values: Values) => values.map((value) => value && value / 1000);

const write = (value: number) => formatEnergy(Math.round(value * 1000));

type Colors = Pick<Series, 'color' | 'above' | 'below'>;

/** The charts of one quantity, or of two that go opposite ways. */
const FLOWS = [
  {
    ...{ place: 'solar', keys: [{ place: 'solar', name: '発電' }], colors: { color: '--solar' } },
    up: (item) => item.pv_wh,
  },
  {
    ...{ place: 'house', keys: [{ place: 'house', name: '消費' }], colors: { color: '--house' } },
    up: (item) => item.house_wh,
  },
  {
    ...{ place: 'grid', ...BOTH_WAYS.grid },
    ...{ up: (item) => item.sold_wh, down: (item) => item.bought_wh },
  },
  {
    ...{ place: 'battery', ...BOTH_WAYS.battery },
    ...{ up: (item) => item.charged_wh, down: (item) => item.discharged_wh },
  },
] as const satisfies readonly {
  /** That of the other period. */
  place: Key['place'];
  keys: readonly Key[];
  colors: Colors;
  up: (item: EnergyItem) => number | null;
  down?: (item: EnergyItem) => number | null;
}[];

/** `isOpen` says that the last item is not over. */
function chartsOf(items: readonly EnergyItem[], isOpen: boolean): BarsOf[] {
  const isSummed = items.map(includesGap);
  const of = (get: (item: EnergyItem) => number | null): Weighed => ({
    ...{ values: amountsOf(items, get), isSummed, isOpen },
  });
  const [solar, house, ...others] = FLOWS;
  const both = [of(solar.up), of(house.up)];
  return [
    {
      ...{ keys: [...solar.keys, ...house.keys], unit: 'kWh', height: HEIGHTS[0], write },
      series: [solar, house].map(({ colors, up }) => ({
        ...colors,
        values: inKwh(of(up).values),
      })),
      scale: fitting(both, energyScale),
    },
    ...others.map((flow, index) => bothWays(flow, HEIGHTS[index + 1] ?? 0, [{ items, isOpen }])),
  ];
}

/** The items of a period that share a chart, with those of the other one after them. */
interface Shown {
  readonly items: readonly EnergyItem[];
  readonly isOpen: boolean;
}

/** The charts with the bars of another period behind them, on the scale that fits both. */
function comparedChartsOf(
  items: readonly EnergyItem[],
  isOpen: boolean,
  others: readonly EnergyItem[],
  name: string,
): BarsOf[] {
  const both = [
    { items, isOpen },
    { items: others, isOpen: false },
  ];
  return FLOWS.map((flow, index) => {
    const height = COMPARED_HEIGHTS[index] ?? 0;
    const pale = { place: flow.place, name };
    if ('down' in flow) return { ...bothWays(flow, height, both), pale };
    const lists = both.map(
      ({ items, isOpen }): Weighed => ({
        ...{ values: amountsOf(items, flow.up), isSummed: items.map(includesGap), isOpen },
      }),
    );
    return {
      ...{ keys: flow.keys, pale, unit: 'kWh', height, write },
      series: lists.map(({ values }, index) => ({
        ...{ ...flow.colors, values: inKwh(values), isPale: index > 0 },
      })),
      scale: fitting(lists, energyScale),
    };
  });
}

type BothWays = Extract<(typeof FLOWS)[number], { down: unknown }>;

/** A chart of what went one way above 0, and of what went the other way below. */
function bothWays({ keys, colors, up, down }: BothWays, height: number, all: readonly Shown[]) {
  const { color, above = color, below = color }: Colors = colors;
  const sides = all.flatMap(({ items, isOpen }, index) => {
    const isSummed = items.map(includesGap);
    const isPale = index > 0;
    return [
      { side: 'up' as const, values: amountsOf(items, up), isSummed, isOpen, isPale },
      { side: 'down' as const, values: amountsOf(items, down), isSummed, isOpen, isPale },
    ];
  });
  return {
    ...{ keys, unit: 'kWh', height, write },
    series: sides.map(({ side, values, isPale }) => ({
      ...{
        color: side === 'up' ? above : below,
        values: inKwh(values),
        side,
        ...(isPale && { isPale }),
      },
    })),
    scale: fitting(sides, (lists) => {
      const of = (wanted: 'up' | 'down') =>
        lists.flatMap((values, index) => (sides[index]?.side === wanted ? values : []));
      return signedEnergyScale(of('up'), of('down'));
    }),
  };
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
  const shown = rows.filter(({ isBefore }) => !isBefore);
  const name = (row: Row | undefined) => NAMES[unit].full(row?.date ?? '');
  const isNothing = (wattHours: number | null) => Number(formatEnergy(wattHours)) === 0;
  const highest = AMOUNTS.map(({ name: what, of }) => {
    const known = shown.filter(({ item }) => of(item) !== null);
    // What was collected over several days is not the most of one.
    const [first, ...others] = known.filter(({ item }) => !includesGap(item));
    if (known.length > 0 && known.every(({ item }) => isNothing(of(item)))) {
      return `${what}はありませんでした。`;
    }
    if (!first) return '';
    const most = others.reduce((a, b) => ((of(b.item) ?? 0) > (of(a.item) ?? 0) ? b : a), first);
    if (isNothing(of(most.item))) return '';
    return `${what}は最大 ${withUnit(formatEnergy(of(most.item)), 'kWh')}（${name(most)}）。`;
  });
  const missing = namesOf(rows, unit, isMissing);
  const summed = namesOf(rows, unit, ({ item }) => includesGap(item));
  return [
    `${withUnit(name(shown[0]), 'から')} ${withUnit(name(shown.at(-1)), 'まで')}の、${each}ごとの電力量。`,
    ...highest,
    summed && `測定が途切れていた間の分を含む${it}（${summed}）は、最大の計算から除いています。`,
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
  const addressOf = useAddress(site);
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
        const address = addressBehind(period, date, addressOf, limits);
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
              // The charts open the same with Enter. The keyboard would have to go through all of them.
              <Link to={address} tabIndex={-1} aria-label={`${NAMES[unit].full(date)}を表示`}>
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

/** So many years fit beside each other on the smallest phones, and with large text, half of them. */
const MOST_YEARS = 6;

/** 0 if it is always written, 1 if it needs some room, and 2 if it needs much of it. */
export function levelOf(
  unit: keyof typeof UNITS,
  date: string,
  index: number,
  count: number,
): 0 | 1 | 2 {
  switch (unit) {
    case 'day':
      // Where the lines are.
      return isMonday(date) ? 0 : 2;
    case 'month':
      return index % 3 === 0 ? 0 : 1;
    case 'year': {
      // The last one always stays.
      const [before, step] = [count - 1 - index, Math.ceil(count / MOST_YEARS)];
      if (before % step !== 0) return 2;
      return count <= MOST_YEARS / 2 || before % (2 * step) === 0 ? 0 : 1;
    }
  }
}

/**
 * What is not known, and why: gaps, and amounts that are missing alone. What else there is to say is beside
 * the totals. Only those of all of the time do not say that they have a beginning.
 */
function Remarks({ period, rows }: { period: Period; rows: readonly Row[] }) {
  const unit = unitOf(period);
  const gaps = gapNotes(rows, unit, KINDS[period.kind].self, UNITS[unit].it);
  const begun = namesOf(rows, unit, ({ marks }) => marks.includes('lacks_start'));
  return (
    <>
      {gaps.map(({ text, hasMissing }) => (
        <p key={text} className={styles.note}>
          {hasMissing ? <span className={styles.missing} aria-hidden="true" /> : '＊'}
          {text}
        </p>
      ))}
      {[...unknownIn(rows, unit)].map(([days, amounts]) => (
        <p key={days} className={styles.note}>
          <span className={styles.missing} aria-hidden="true" />
          {days}：{amounts.join('、')}の値がありません。
        </p>
      ))}
      {period.kind === 'all' && begun && (
        <p className={styles.note}>
          ＊{begun}：{MARKS.lacks_start}
        </p>
      )}
    </>
  );
}

/** The amounts that are not known although others are, by the days on which that is so. */
function unknownIn(rows: readonly Row[], unit: keyof typeof UNITS): Map<string, string[]> {
  const unknown = new Map<string, string[]>();
  for (const { name, of } of AMOUNTS) {
    const days = namesOf(rows, unit, ({ item }) => hasEnergy(item) && of(item) === null);
    if (days) unknown.set(days, [...(unknown.get(days) ?? []), name]);
  }
  return unknown;
}
