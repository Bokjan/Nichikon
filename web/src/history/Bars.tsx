import { memo, useMemo } from 'react';
import { Link, useNavigate } from 'react-router';
import type { EnergyItem, Periods, Site } from '../api/client';
import { energyScale, INTERVALS_OF_HOUR, signedEnergyScale } from '../charts/axis';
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
import type { Switches, Visible } from '../charts/switches';
import { AMOUNTS, hasEnergy } from '../energy/columns';
import { BOTH_WAYS } from '../energy/curves';
import type { Part } from '../energy/update';
import { formatDay, formatEnergy, NONE, partsOf, withUnit } from '../format';
import ui from '../ui/ui.module.css';
import { useAddress } from './address';
import styles from './Bars.module.css';
import { isFixed, labelOf, nameOf, paleName, yearText } from './compare';
import { EventNotes, lackingIn } from './EventNotes';
import { eventsOf, NO_EVENTS, notesOnBars, notesOnTime, onBarAxis, wordsOf } from './events';
import { Frame } from './Frame';
import { fitting, type Weighed } from './fit';
import { gapNotes } from './gaps';
import { hoursOfDay } from './hours';
import { includesGap, MARKS } from './notes';
import { dateOf, KINDS, type Limits, type Period, type Unit } from './period';
import {
  addressBehind,
  firstShown,
  fullNameOf,
  isMissing,
  NAMES,
  type Named,
  namesOf,
  type Row,
  rowsOf,
  shortNameOf,
} from './rows';
import { type ComparisonData, hasRoom, otherIn, type PeriodData } from './usePeriod';

/** What differs between hours, days, months and years. */
const UNITS = {
  hour: {
    each: withUnit(1, '時間'),
    all: withUnit(1, '時間分'),
    it: '時間',
    page: 6,
    left: PLOT.left,
  },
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
  /** What is off in the legends. */
  switches: Switches;
}

/** The energy of each hour, day, month or year of a period as bars, or why they are not there. */
export const BarCourse = memo(function BarCourse(props: SectionProps) {
  const { data, picture, site, limits, switches } = props;
  const { period, items } = data;
  const { value, asOf, hasFailed } = items;
  const drawn = value === null ? (hasFailed ? null : picture) : data;
  const { unit } = KINDS[period.kind];
  const { each, it } = UNITS[unit];
  const height = hasRoom(data.comparison) ? COMPARED_HEIGHT : HEIGHT;
  return (
    <Frame
      {...{ period, asOf, site, hasFailed, height }}
      remark={`${each}ごと`}
      bar={
        <p className={styles.hint}>
          {unit === 'hour' ? (
            // An hour has no screen of its own. For the mouse, there is nothing to say.
            <span className={styles.touch}>押すと値を表示</span>
          ) : (
            <>
              <span className={styles.mouse}>クリックでその{it}を表示</span>
              <span className={styles.touch}>押すと、値とその{it}へのリンクを表示</span>
            </>
          )}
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
          {...{ height, site, limits, switches }}
        />
      )}
    </Frame>
  );
});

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
  switches: Switches;
}

function Bars(props: Props) {
  const { period, items, asked, comparison, height, site, limits, switches } = props;
  const { timezone: timeZone } = site;
  const addressOf = useAddress(site);
  const navigate = useNavigate();
  const { unit } = KINDS[period.kind];
  const { it, page, left } = UNITS[unit];
  const rows = useMemo(
    () => rowsOf(period, items, asked, limits.first, timeZone),
    [period, items, asked, limits.first, timeZone],
  );
  // Only something new may draw the bars again, and neither the finger that slides over them nor an answer
  // that says the same as the one before.
  const isOpen = rows.at(-1)?.isOpen ?? false;
  const other = otherIn(comparison);
  const isApart = hasRoom(comparison);
  const compare = comparison?.compare ?? null;
  const others = comparison?.items?.value ?? null;
  const otherAsked = comparison?.items?.time ?? null;
  const otherRows = useMemo(
    () =>
      other && others && otherAsked !== null
        ? rowsOf(other, others, otherAsked, limits.first, timeZone)
        : [],
    [other, others, otherAsked, limits.first, timeZone],
  );
  const places = useMemo(() => placesOf(period, items, timeZone), [period, items, timeZone]);
  const otherPlaces = useMemo(
    () => (other && others ? placesOf(other, others, timeZone) : []),
    [other, others, timeZone],
  );
  const pairs = useMemo(() => pairsOf(places, otherPlaces), [places, otherPlaces]);
  const count = places.length;
  // The other month can be longer, or shorter, and it can be the one that is not over.
  const othersCount = others?.length ?? 0;
  const lastPair = pairs.reduce<number>(
    (last, at, index) => (at === null || at >= othersCount ? last : index),
    -1,
  );
  const isOtherOpen = otherRows[pairs[lastPair] ?? -1]?.isOpen ?? false;
  const label = other && compare ? paleName(other, period, compare) : null;
  const charts = useMemo(() => {
    const shown = items.slice(firstShown(period, items));
    if (!isApart) return chartsOf(shown, isOpen, unit);
    const beside = pairs
      .slice(0, lastPair + 1)
      .map((index) => (index === null ? null : (others?.[index] ?? null)));
    const both = [
      { items: shown, isOpen },
      { items: beside, isOpen: isOtherOpen },
    ];
    return comparedChartsOf(both, label, unit);
  }, [period, items, isOpen, label, isApart, others, isOtherOpen, pairs, lastPair, unit]);
  const marked = props.events?.value ?? null;
  const markedAt = props.events?.time ?? 0;
  const events = useMemo(
    () => (marked ? eventsOf(marked, markedAt) : NO_EVENTS),
    [marked, markedAt],
  );
  const lanes = onBarAxis(events, rows);
  const otherName = other && compare ? nameOf(other, period, compare) : undefined;
  const otherLabel = other && compare ? labelOf(other, period, compare) : '';
  const lines = useMemo(
    () => places.flatMap((place, index) => (hasLine(place, index, unit) ? [index] : [])),
    [unit, places],
  );
  if (!rows.some(({ item }) => hasEnergy(item))) {
    return <NoCharts text={`${KINDS[period.kind].self}の電力量は分かりません。`} height={height} />;
  }
  const addressAt = (index: number) => {
    const date = places[index]?.date ?? null;
    return date === null ? null : addressBehind(period, date, addressOf, limits);
  };
  const nameAt = (index: number) => {
    const place = places[index];
    return place ? fullNameOf(place, unit) : '';
  };
  const titleAt = (index: number) => `${nameAt(index)}${rows[index]?.isOpen ? '（途中）' : ''}`;
  /** What the other period has at the same place. */
  const otherAt = (index: number) => {
    const row = otherRows[pairs[index] ?? -1];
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
    const place = places[index];
    const theirs = otherPlaces[pairs[index] ?? -1];
    if (!place) return undefined;
    if (!theirs) {
      return `${otherName}に${place.hour?.from ?? shortNameOf(place, unit)}はありません。`;
    }
    // An hour does not say of which day it is.
    const day = theirs.hour ? `${formatDay(other.from)} ` : '';
    const year =
      unit === 'hour' || unit === 'day'
        ? yearText(theirs.date ?? other.from, place.date ?? period.from)
        : '';
    // Beside a day that has only begun, all of another one looks like a lot.
    const all = rows[index]?.isOpen ? `（${UNITS[unit].all}）` : '';
    const row = otherRows[pairs[index] ?? -1];
    // The hour is the same, and with it, there would not be enough room on a phone.
    if (!row) return `${otherLabel}：${year}${day.trim() || fullNameOf(theirs, unit)}（これから）`;
    const text = `${otherLabel}：${year}${day}${fullNameOf(theirs, unit)}`;
    if (row.isOpen) return `${text}（途中）`;
    return `${text}${hasEnergy(row.item) ? all : '（測定値なし）'}`;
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
  const last = Math.max(lastPair, rows.length - 1);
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
        {label !== null &&
          `${compare && isFixed(compare) ? otherName : label}の値も並べて表示しています。`}
      </p>
      <BarStack
        {...{ charts, switches, count, lines, left, page, lanes, last }}
        axis={`${period.kind} ${period.from}`}
        first={Math.max(
          rows.findIndex(({ isBefore }) => !isBefore),
          0,
        )}
        usual={rows.length - 1}
        present={rows.length < count ? rows.length : null}
        label={`${it}ごとの値`}
        help={`矢印キーで${it}を選びます。${unit === 'hour' ? '' : `Enterキーでその${it}を表示します。`}`}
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
      <Labels {...{ period, rows, places, site, limits, left }} />
      <Remarks {...{ period, rows }} />
      <EventNotes
        // The same as below the curves, where there are some.
        notes={
          unit === 'hour' || KINDS[period.kind].hasPower
            ? notesOnTime(events, items, period, timeZone)
            : notesOnBars(events, rows, unit)
        }
        // The remarks say on which days.
        hasMissing={false}
        truncated={marked?.truncated ?? []}
        lacking={lackingIn(props.events, comparison?.items ?? null, otherName)}
      />
    </>
  );
}

type Values = readonly (number | null)[];
/** `null` where another period has nothing at the same place. */
type Items = readonly (EnergyItem | null)[];

/** What the house uses is calculated, and can be negative by a few Wh. */
const amountsOf = (items: Items, of: (item: EnergyItem) => number | null) =>
  items.map((item) => {
    const value = item && of(item);
    return value === null ? null : Math.max(value, 0);
  });

const areSummed = (items: Items) => items.map((item) => item !== null && includesGap(item));

const inKwh = (values: Values) => values.map((value) => value && value / 1000);

const write = (value: number) => formatEnergy(Math.round(value * 1000));

type Colors = Pick<Series, 'color' | 'above' | 'below'>;

/**
 * The charts of one quantity, or of two that go opposite ways. Beside another period, generation and consumption have a
 * chart each: on a phone, 31 days have no room for four bars each.
 */
const FLOWS = [
  {
    ...{ place: 'solar', keys: [{ place: 'solar', name: '発電' }], colors: { color: '--solar' } },
    ...{ height: 8.5, up: (item) => item.pv_wh },
  },
  {
    ...{ place: 'house', keys: [{ place: 'house', name: '消費' }], colors: { color: '--house' } },
    ...{ height: 8.5, up: (item) => item.house_wh },
  },
  {
    ...{ place: 'grid', ...BOTH_WAYS.grid, height: 8.5 },
    ...{ up: (item) => item.bought_wh, down: (item) => item.sold_wh },
  },
  {
    ...{ place: 'battery', ...BOTH_WAYS.battery, height: 8.5 },
    ...{ up: (item) => item.charged_wh, down: (item) => item.discharged_wh },
  },
] as const satisfies readonly {
  /** That of the other period. */
  place: Key['place'];
  keys: readonly Key[];
  colors: Colors;
  /** In rem. */
  height: number;
  up: (item: EnergyItem) => number | null;
  down?: (item: EnergyItem) => number | null;
}[];

/** `isOpen` says that the last item is not over. */
function chartsOf(items: Items, isOpen: boolean, unit: Unit): BarsOf[] {
  const isSummed = areSummed(items);
  const of = (get: (item: EnergyItem) => number | null): Weighed => ({
    ...{ values: amountsOf(items, get), isSummed, isOpen },
  });
  const [solar, house, ...others] = FLOWS;
  const both = [of(solar.up), of(house.up)];
  return [
    {
      ...{ keys: [...solar.keys, ...house.keys], unit: 'kWh', height: 11, write },
      series: [solar, house].map(({ colors, up }) => ({
        ...colors,
        values: inKwh(of(up).values),
      })),
      scaleOf: scaleOf(both, unit),
    },
    ...others.map((flow) => bothWays(flow, [{ items, isOpen }], unit)),
  ];
}

/** The steps of the axis are smaller for hours, which mostly have less than 1 kWh. */
const stepsOf = (unit: Unit) => (unit === 'hour' ? INTERVALS_OF_HOUR : undefined);

/** The scale for some lists that go up from 0, and of which only some may be visible. */
const scaleOf =
  (lists: readonly Weighed[], unit: Unit) =>
  ({ has }: Visible) =>
    fitting(
      lists.filter((_, index) => has[index]),
      (lists) => energyScale(lists, stepsOf(unit)),
    );

/** The items of a period that share a chart, with those of the other one after them. */
interface Shown {
  readonly items: Items;
  readonly isOpen: boolean;
}

/**
 * The charts with the bars of another period behind them, on the scale that fits both. Without a name, there is no
 * other period, and only the room for it.
 */
function comparedChartsOf(both: readonly Shown[], name: string | null, unit: Unit): BarsOf[] {
  return FLOWS.map((flow) => {
    const pale = name === null ? {} : { pale: { place: flow.place, name } };
    if ('down' in flow) return { ...bothWays(flow, both, unit), ...pale };
    const lists = both.map(
      ({ items, isOpen }): Weighed => ({
        ...{ values: amountsOf(items, flow.up), isSummed: areSummed(items), isOpen },
      }),
    );
    return {
      ...{ keys: flow.keys, ...pale, unit: 'kWh', height: flow.height, write },
      series: lists.map(({ values }, index) => ({
        ...{ ...flow.colors, values: inKwh(values), isPale: index > 0 },
      })),
      scaleOf: scaleOf(lists, unit),
    };
  });
}

const heightOf = (charts: readonly BarsOf[]) => stackHeight(charts.map(({ height }) => height));
/** Of all charts, in rem, for what takes their place. It is the same without values, and for all units. */
const HEIGHT = heightOf(chartsOf([], false, 'day'));
const COMPARED_HEIGHT = heightOf(comparedChartsOf([], null, 'day'));

type BothWays = Extract<(typeof FLOWS)[number], { down: unknown }>;

/** A chart of what went one way above 0, and of what went the other way below. */
function bothWays({ keys, colors, height, up, down }: BothWays, all: readonly Shown[], unit: Unit) {
  const { color, above = color, below = color }: Colors = colors;
  const sides = all.flatMap(({ items, isOpen }, index) => {
    const isSummed = areSummed(items);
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
    scaleOf: ({ has, side }: Visible) => {
      const shown = sides.filter((_, index) => has[index]);
      return fitting(shown, (lists) => {
        const of = (wanted: 'up' | 'down') =>
          lists.flatMap((values, index) => (shown[index]?.side === wanted ? values : []));
        return signedEnergyScale(of('up'), of('down'), side, stepsOf(unit));
      });
    },
  };
}

/** The hours, days, months or years on the axis, also those to come. Of all of the time, there are no others. */
function placesOf(period: Period, items: readonly EnergyItem[], timeZone: string): Named[] {
  if (KINDS[period.kind].unit === 'hour') {
    return hoursOfDay(items, period.to, timeZone).map((hour) => ({ date: null, hour }));
  }
  const places: Named[] = [];
  for (let index = firstShown(period, items); ; index++) {
    const date = dateOf(period, index);
    const isOver = period.kind === 'all' ? index >= items.length : date >= period.to;
    if (isOver) return places;
    places.push({ date, hour: null });
  }
}

/**
 * Which place of another period belongs to each one, `null` if none does. The first day belongs to the first one,
 * and so on. But hours belong together by the clock: on a day on which that is changed, one is missing or comes
 * twice, and from then on, each one would be beside a wrong one.
 */
function pairsOf(places: readonly Named[], others: readonly Named[]): (number | null)[] {
  return places.map(({ hour }, index) => {
    const at = hour ? others.findIndex((other) => other.hour?.from === hour.from) : index;
    return at in others ? at : null;
  });
}

/** Where there is a line from the top to the bottom: each Monday, and at 6, 12 and 18 o'clock. */
function hasLine({ date, hour }: Named, index: number, unit: Unit): boolean {
  if (unit === 'hour') return index > 0 && isQuarter(hour?.clock ?? null);
  return unit === 'day' && isMonday(date ?? '');
}

const isQuarter = (clock: number | null) => clock !== null && clock % 6 === 0;

const isMonday = (date: string) => partsOf(date).weekday === 1;

/** The bars in words, for those who cannot see them. */
function summaryOf(rows: readonly Row[], unit: Unit): string {
  const { each, it } = UNITS[unit];
  const shown = rows.filter(({ isBefore }) => !isBefore);
  const name = (row: Row | undefined) => (row ? fullNameOf(row, unit) : '');
  const [from, to] = [shown[0], shown.at(-1)];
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
    return `${what}は最大${withUnit(formatEnergy(of(most.item)), 'kWh')}（${name(most)}）。`;
  });
  const missing = namesOf(rows, unit, isMissing);
  const summed = namesOf(rows, unit, ({ item }) => includesGap(item));
  return [
    `${withUnit(from?.hour?.from ?? name(from), 'から')}${withUnit(to?.hour?.to ?? name(to), 'まで')}の、${each}ごとの電力量。`,
    ...highest,
    summed && `測定が途切れていた間の分を含む${it}（${summed}）は、最大の計算から除いています。`,
    missing && `測定値がない${it}があります（${missing}）。`,
  ].join('');
}

interface LabelsProps {
  period: Period;
  rows: readonly Row[];
  places: readonly Named[];
  site: Site;
  limits: Limits;
  left: number;
}

/**
 * The hours, days, months or years below the bars. Each leads to its own screen, except for an hour. Where there
 * is no room for all, only some of them are written, by their `data-level`. A mark says that there is something
 * to know.
 */
function Labels({ period, rows, places, site, limits, left }: LabelsProps) {
  const addressOf = useAddress(site);
  const { unit } = KINDS[period.kind];
  const count = places.length;
  return (
    <ol
      className={styles.labels}
      // The seven days of a week have room for their names everywhere.
      data-unit={period.kind === 'week' ? 'weekday' : unit}
      aria-label={`${KINDS[period.kind].self}の${UNITS[unit].it}`}
      // There is nothing to press, and the charts and the table say which hour it is.
      aria-hidden={unit === 'hour' || undefined}
    >
      {places.map(({ date: from, hour }, index) => {
        const date = from ?? '';
        const { day, month, year, weekdayName } = partsOf(date);
        const address = from === null ? null : addressBehind(period, from, addressOf, limits);
        const { marks = [], isOpen = false } = rows[index] ?? {};
        const text = {
          hour: hour !== null && hour.clock !== null && (
            <span className={styles.number}>{withUnit(hour.clock, '時')}</span>
          ),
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
            key={hour?.from ?? date}
            style={{ left: leftAt(index / count, left), width: widthOf(1 / count, left) }}
            data-level={hour ? hourLevel(hour.clock) : levelOf(unit, date, index, count)}
          >
            {(marks.length > 0 || isOpen) && (
              <span className={styles.mark} data-open={isOpen || undefined} aria-hidden="true">
                {marks.length > 0 && '＊'}
                {isOpen && '途中'}
              </span>
            )}
            {address !== null && unit !== 'hour' ? (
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

/** The same as {@link levelOf}: at 0, 6, 12 and 18 o'clock always, and each third hour where there is some room. */
function hourLevel(clock: number | null): 0 | 1 | 2 {
  if (isQuarter(clock)) return 0;
  return clock !== null && clock % 3 === 0 ? 1 : 2;
}

/** So many years fit beside each other on the smallest phones, and with large text, half of them. */
const MOST_YEARS = 6;

/** 0 if it is always written, 1 if it needs some room, and 2 if it needs much of it. */
export function levelOf(unit: Unit, date: string, index: number, count: number): 0 | 1 | 2 {
  switch (unit) {
    case 'hour':
      return 0;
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
  const { unit } = KINDS[period.kind];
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
function unknownIn(rows: readonly Row[], unit: Unit): Map<string, string[]> {
  const unknown = new Map<string, string[]>();
  for (const { name, of } of AMOUNTS) {
    const days = namesOf(rows, unit, ({ item }) => hasEnergy(item) && of(item) === null);
    if (days) unknown.set(days, [...(unknown.get(days) ?? []), name]);
  }
  return unknown;
}
