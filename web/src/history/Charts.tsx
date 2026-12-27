import { memo, useMemo, useState } from 'react';
import { Link } from 'react-router';
import type { EnergyItem, Periods, Power, Site } from '../api/client';
import {
  dayStarts,
  PERCENT_SCALE,
  powerScale,
  signedPowerScale,
  visibleTicks,
} from '../charts/axis';
import { leftAt, visiblePart, widthOf } from '../charts/geometry';
import type { Meaning } from '../charts/meaning';
import type { Series } from '../charts/option';
import { type Key, NoCharts, stackHeight, type Row as Value } from '../charts/parts';
import { type Chart, Stack } from '../charts/Stack';
import { partOf, type Span } from '../charts/span';
import type { Switches } from '../charts/switches';
import { useZoom, type Zoom } from '../charts/useZoom';
import { ZoomBar } from '../charts/ZoomBar';
import { BOTH_WAYS, inKw, inSignedKw, meaningsOf, rowsAt } from '../energy/curves';
import {
  describePower,
  firstMeasured,
  isAveraged,
  lastMeasured,
  limitsOf,
  longestSpanText,
  spanText,
  stepText,
  timeAt,
} from '../energy/power';
import type { Part } from '../energy/update';
import { addDays, dateIn, formatDay, partsOf, withUnit } from '../format';
import ui from '../ui/ui.module.css';
import { useAddress } from './address';
import styles from './Charts.module.css';
import { labelOf, nameOf, paleName, yearText } from './compare';
import { EventNotes, lackingIn } from './EventNotes';
import { eventsOf, NO_EVENTS, notesOnTime, onTimeAxis, wordsAt } from './events';
import { Frame } from './Frame';
import { type Days, KINDS, type Period } from './period';
import { type ComparisonData, hasRoom, otherIn, type PeriodData, usePartOfWeek } from './usePeriod';

const MINUTE_MS = 60_000;

interface CourseProps {
  data: PeriodData;
  /** The period before, for as long as the curves of this one are not there. */
  picture: PeriodData | null;
  site: Site;
  now: number;
  today: string;
  /** What is off in the legends. */
  switches: Switches;
  /** Whether somebody is looking. */
  canFetch: boolean;
}

/** The course of the power in a day or a week, or why it is not there. */
export const Course = memo(function Course(props: CourseProps) {
  const { data, picture, site, now, today, switches, canFetch } = props;
  const { timezone: timeZone } = site;
  const { period } = data;
  const all = data.power ?? NO_PART;
  const { value: power, hasFailed } = all;
  const curves = power ?? (hasFailed ? null : (picture?.power?.value ?? null));
  const isWeek = period.kind === 'week';
  const height = hasRoom(data.comparison) ? COMPARED_HEIGHT : HEIGHT;

  const zoom = useZoom(`${period.kind} ${period.from}`);
  const starts = useMemo(
    () => (curves && isWeek ? startsOf(curves, timeZone) : []),
    [curves, isWeek, timeZone],
  );
  const { settled } = zoom;
  // A day has its values by the minute from the beginning, or not at all.
  const wanted = useMemo(
    () => (settled && isWeek ? daysIn(settled, starts, period) : null),
    [settled, isWeek, starts, period],
  );
  const days = useEnough(wanted);
  const part = usePartOfWeek(site, period, days, canFetch);
  // Until it is there, and wherever it is not enough, the averages of the week stay.
  const isFine =
    power !== null && zoom.span !== null && part !== null && isEnough(part.value, power, zoom.span);
  const { value: drawn, asOf } = isFine ? part : all;

  const isDrawn = power !== null && firstMeasured(power) !== null;
  return (
    <Frame
      {...{ period, asOf, site, hasFailed, height }}
      remark={
        drawn && isAveraged(drawn)
          ? `${drawn.step_s < 3600 ? withUnit(drawn.step_s / 60, '分') : withUnit(drawn.step_s / 3600, '時間')}ごとの平均`
          : null
      }
      bar={
        <ZoomBar
          zoom={zoom}
          spanText={(span) =>
            power ? spanText(span, limitsOf(power).start, timeZone, isWeek) : ''
          }
          longest={longestSpanText(isWeek)}
          isOn={isDrawn}
        />
      }
      isPicture={power === null}
    >
      {curves && (
        <Charts
          power={curves}
          drawn={drawn ?? curves}
          // Until its own are there, those that belong to the picture.
          events={(power === null ? picture : data)?.events ?? null}
          comparison={(power === null ? picture : data)?.comparison ?? null}
          items={(power === null ? picture : data)?.items.value ?? null}
          {...{ height, zoom, switches, starts, period, site, now, today }}
        />
      )}
    </Frame>
  );
});

/** For the type only: a day and a week always have the power. */
const NO_PART: Part<Power> = { value: null, time: null, asOf: null, hasFailed: false };

function startsOf(power: Power, timeZone: string): number[] {
  const { start, end } = limitsOf(power);
  return dayStarts(start, end, timeZone, 7);
}

/** How exact a span is. It is in whole minutes only where it has been marked with the mouse. */
const TOLERANCE = 0.5;

/** The one or two days in which all of the span is, or `null` if it touches more of them. */
function daysIn({ from, to }: Span, starts: readonly number[], period: Period): Days | null {
  const first = starts.filter((at) => at <= from + TOLERANCE).length - 1;
  const last = starts.filter((at) => at < to - TOLERANCE).length - 1;
  if (last - first > 1) return null;
  return { from: addDays(period.from, first), to: addDays(period.from, last + 1) };
}

/** The days that are wanted, or those from before as long as they contain them, which are there already. */
function useEnough(wanted: Days | null): Days | null {
  const [days, setDays] = useState(wanted);
  if (wanted && days && days.from <= wanted.from && wanted.to <= days.to) return days;
  if (days !== wanted) setDays(wanted);
  return wanted;
}

/** Whether a part of a period has all of what is visible, and is finer than the whole. */
function isEnough(part: Power | null, whole: Power, { from, to }: Span): part is Power {
  if (part === null || part.step_s >= whole.step_s) return false;
  const { start } = limitsOf(whole);
  const [first, last] = [limitsOf(part).start, limitsOf(part).end].map(
    (time) => (time - start) / MINUTE_MS,
  ) as [number, number];
  return first <= from + TOLERANCE && to - TOLERANCE <= last;
}

interface Props {
  /** Of all of the period. */
  power: Power;
  /** What the lines show: the same, or finer values of a part of it. */
  drawn: Power;
  zoom: Zoom;
  switches: Switches;
  /** Where the days of a week begin. */
  starts: readonly number[];
  events: Part<Periods> | null;
  comparison: ComparisonData | null;
  /** Of all of the period, by hour or by day. */
  items: readonly EnergyItem[] | null;
  height: number;
  period: Period;
  site: Site;
  now: number;
  today: string;
}

/** Four charts below each other, with the same time axis. */
function Charts(props: Props) {
  const { power, drawn, zoom, starts, comparison, height, period, site, now, today } = props;
  const { timezone: timeZone } = site;
  const { start, end } = limitsOf(power);
  const isWeek = period.kind === 'week';
  const length = (end - start) / MINUTE_MS;
  // Only something new may draw the charts again, and not the finger that slides over them.
  const offset = (limitsOf(drawn).start - start) / MINUTE_MS;
  const other = otherIn(comparison);
  const isApart = hasRoom(comparison);
  const compare = comparison?.compare ?? null;
  const values = comparison?.power?.value ?? null;
  const valuesAt = comparison?.power?.time ?? 0;
  const label = other && compare ? paleName(other, period, compare) : null;
  const charts = useMemo(
    () => (isApart ? comparedChartsOf(drawn, offset, values, label) : chartsOf(drawn)),
    [drawn, offset, values, label, isApart],
  );
  const marked = props.events?.value ?? null;
  const markedAt = props.events?.time ?? 0;
  const events = useMemo(
    () => (marked ? eventsOf(marked, markedAt) : NO_EVENTS),
    [marked, markedAt],
  );
  const otherName = other && compare ? nameOf(other, period, compare) : undefined;
  const otherLabel = other && compare ? labelOf(other, period, compare) : '';
  const { marks, lanes } = useMemo(() => onTimeAxis(events, start), [events, start]);
  /** The step of the other period at the same place on the axis, which can be longer or shorter. */
  const otherAt = (index: number) => {
    if (!values) return null;
    const at = Math.floor((offset * 60 + index * drawn.step_s) / values.step_s);
    if (at < values.pv_power_w.length) return { at, isToCome: false };
    // It can be the one that is not over.
    const time = timeAt(values, at);
    return valuesAt < time && time < limitsOf(values).end ? { at, isToCome: true } : null;
  };
  const view = useMemo(() => zoom.span ?? { from: 0, to: length }, [zoom.span, length]);
  const ticks = useMemo(
    () => visibleTicks(start, end, timeZone, view, starts),
    [start, end, timeZone, view, starts],
  );
  const summary = useMemo(
    () => describePower(power, (index) => stepText(power, index, timeZone, isWeek)),
    [power, timeZone, isWeek],
  );
  const measured = [power, drawn].flatMap((power) => {
    const [first, last] = [firstMeasured(power), lastMeasured(power)];
    return first === null || last === null
      ? []
      : [first, last].map((index) => (timeAt(power, index) - start) / MINUTE_MS);
  });
  // What is still to come has something to compare with.
  const lastOther = Math.min(
    ((values && lastMeasured(values)) ?? 0) * ((values?.step_s ?? 0) / 60),
    length - drawn.step_s / 60,
  );
  if (firstMeasured(power) === null) {
    const text = `${KINDS[period.kind].self}の電力と残量の測定値はありません。`;
    return <NoCharts text={text} height={height} />;
  }
  return (
    <>
      <p className={ui.hidden}>{summary}</p>
      <Stack
        {...{ charts, zoom, ticks, length, marks, lanes, offset }}
        switches={props.switches}
        first={Math.min(...measured)}
        last={Math.max(...measured, lastOther)}
        usual={Math.max(...measured)}
        stepMinutes={drawn.step_s / 60}
        hasTickLines
        timeOf={(index) => stepText(drawn, index, timeZone, isWeek)}
        rowsAt={(index) => {
          const rows = rowsAt(drawn, index);
          const there = otherAt(index);
          if (!other) return rows;
          return comparedRows(
            rows,
            values && there && !there.isToCome ? rowsAt(values, there.at) : null,
          );
        }}
        otherTimeOf={(index) => {
          const there = otherAt(index);
          if (!values || !there) return undefined;
          const { at, isToCome } = there;
          const [date = '', beside = ''] = [timeAt(values, at), timeAt(drawn, index)].map((time) =>
            dateIn(time, timeZone),
          );
          const year = yearText(date, beside);
          // The time is the same, and with it, there would not be enough room on a phone.
          if (isToCome) return `${otherLabel}：${year}${formatDay(date)}（これから）`;
          return `${otherLabel}：${year}${stepText(values, at, timeZone, true)}`;
        }}
        otherName={otherName}
        remarksAt={(index, isShown) => {
          const [from, to] = [index, index + 1].map((step) => timeAt(drawn, step));
          return wordsAt(events, { start: from ?? 0, end: to ?? 0 }, isShown);
        }}
        spanText={(span) => spanText(span, start, timeZone, isWeek)}
        longestSpan={longestSpanText(isWeek)}
        present={(now - start) / MINUTE_MS}
      />
      {isWeek && <DaysBelow {...{ starts, view, period, site, today }} />}
      <EventNotes
        notes={notesOnTime(events, props.items ?? [], period, timeZone)}
        hasMissing={events.missing.length > 0}
        truncated={marked?.truncated ?? []}
        lacking={lackingIn(props.events, comparison?.power ?? null, otherName)}
      />
    </>
  );
}

/**
 * The rows with the values of the other period. What flows one way now and went the other way then has another
 * name there.
 */
function comparedRows(rows: readonly Value[], others: readonly Value[] | null): Value[] {
  return rows.map((row, index) => {
    const other = others?.[index];
    // They would be a third number for the same. Also where the other one has nothing, so that nothing moves.
    const own = { ...row, most: undefined, also: undefined };
    if (!other) return own;
    return {
      ...own,
      other: other.name === row.name ? other.value : `${other.name} ${other.value}`,
    };
  });
}

type Colors = Pick<Series, 'color' | 'above' | 'below'>;

/**
 * What the charts show if there is another period behind them, in their order. Generation and consumption have a chart
 * each, since four lines would be too many.
 */
const COMPARED = [
  {
    ...{ place: 'solar', keys: [{ place: 'solar', name: '発電' }], colors: { color: '--solar' } },
    ...{ height: 8.5, of: (power) => power.pv_power_w },
  },
  {
    ...{ place: 'house', keys: [{ place: 'house', name: '消費' }], colors: { color: '--house' } },
    ...{ height: 8.5, of: (power) => power.house_power_w },
  },
  {
    ...{ place: 'grid', ...BOTH_WAYS.grid, isSigned: true },
    ...{ height: 8.5, of: (power) => power.grid_power_w },
  },
  {
    ...{ place: 'battery', ...BOTH_WAYS.battery, isSigned: true },
    ...{ height: 8.5, of: (power) => power.battery_power_w },
  },
] as const satisfies readonly {
  /** That of the other period. */
  place: Key['place'];
  keys: readonly Key[];
  colors: Colors;
  isSigned?: boolean;
  /** In rem. */
  height: number;
  of: (power: Power) => readonly (number | null)[];
}[];

/**
 * The charts with the lines of another period behind them, on the scale that fits both. `offset` is where the
 * first step is, in minutes. The other period begins where the axis does, and can have longer steps.
 */
function comparedChartsOf(
  power: Power,
  offset: number,
  other: Power | null,
  name: string | null,
): Chart[] {
  const [mine, theirs] = [meaningsOf(power), other && meaningsOf(other)];
  const stepMinutes = (other?.step_s ?? 0) / 60;
  const behind = (colors: Colors, values: readonly (number | null)[] | null, meaning?: Meaning) =>
    values && meaning ? [{ ...colors, values, meaning, isPale: true, stepMinutes }] : [];
  /** The steps of the other period within some of this one. */
  const partOfOther = (values: readonly (number | null)[], from: number, to: number) => {
    const [first, last] = [from, to].map(
      (step) => (offset + (step * power.step_s) / 60) / stepMinutes,
    ) as [number, number];
    return values.slice(Math.max(Math.floor(first), 0), Math.max(Math.ceil(last), 0));
  };
  /** Without a name, there is no other period, and only the room for it. */
  const paleOf = (place: Key['place']) => (name === null ? {} : { pale: { place, name } });
  const flows = COMPARED.map((one): Chart => {
    const { place, keys, colors, height, of } = one;
    const isSigned = 'isSigned' in one;
    const inUnit = isSigned ? inSignedKw : inKw;
    const [values, others] = [of(power), other && of(other)];
    return {
      ...{ keys, ...paleOf(place), unit: 'kW', height },
      series: [
        { ...colors, values: inUnit(values), isArea: true, meaning: mine.power },
        ...behind(colors, others && inUnit(others), theirs?.power),
      ],
      scaleOf: (from, to, { has: [hasMine, hasOther], side }) => {
        const all = [
          hasMine ? values.slice(from, to) : [],
          hasOther && others ? partOfOther(others, from, to) : [],
        ];
        return isSigned ? signedPowerScale(all.flat(), side) : powerScale(all);
      },
    };
  });
  const charge: Chart = {
    ...chargeOf(power),
    ...paleOf('battery'),
  };
  return [
    ...flows,
    {
      ...charge,
      series: [
        ...charge.series,
        ...behind({ color: '--battery' }, other?.soc_percent ?? null, theirs?.charge),
      ],
    },
  ];
}

/** How full the battery was. */
function chargeOf(power: Power): Chart {
  return {
    keys: [{ place: 'battery', name: '蓄電池の残量' }],
    unit: '%',
    // The hours of a day are below it.
    height: 7.25,
    series: [
      {
        ...{ color: '--battery', values: power.soc_percent },
        ...{ isArea: true, meaning: meaningsOf(power).charge },
      },
    ],
    // How full it is can only be seen between empty and full.
    scaleOf: () => PERCENT_SCALE,
  };
}

function chartsOf(power: Power): Chart[] {
  const meaning = meaningsOf(power);
  const { pv_power_w, house_power_w, grid_power_w, battery_power_w } = power;
  const shape = { isArea: true, meaning: meaning.power };
  return [
    {
      keys: [
        { place: 'solar', name: '発電' },
        { place: 'house', name: '消費' },
      ],
      unit: 'kW',
      height: 11,
      series: [
        { color: '--solar', values: inKw(pv_power_w), ...shape },
        { color: '--house', values: inKw(house_power_w), meaning: meaning.power },
      ],
      scaleOf: (from, to, { has }) =>
        powerScale(
          [pv_power_w, house_power_w]
            .filter((_, index) => has[index])
            .map((values) => values.slice(from, to)),
        ),
    },
    {
      keys: BOTH_WAYS.grid.keys,
      unit: 'kW',
      height: 8.5,
      series: [{ ...BOTH_WAYS.grid.colors, values: inSignedKw(grid_power_w), ...shape }],
      scaleOf: (from, to, { side }) => signedPowerScale(grid_power_w.slice(from, to), side),
    },
    {
      keys: BOTH_WAYS.battery.keys,
      unit: 'kW',
      height: 8.5,
      series: [{ ...BOTH_WAYS.battery.colors, values: inSignedKw(battery_power_w), ...shape }],
      scaleOf: (from, to, { side }) => signedPowerScale(battery_power_w.slice(from, to), side),
    },
    chargeOf(power),
  ];
}

/** Charts are as high without values as with them. */
const NO_POWER: Power = {
  ...{ start: '', end: '', step_s: 60 },
  ...{ pv_power_w: [], pv_power_max_w: [], house_power_w: [], house_power_max_w: [] },
  ...{ grid_power_w: [], battery_power_w: [], soc_percent: [], dischargeable_wh: [] },
};
const heightOf = (charts: readonly Chart[]) => stackHeight(charts.map(({ height }) => height));
/** Of all charts, in rem, for what takes their place. */
const HEIGHT = heightOf(chartsOf(NO_POWER));
const COMPARED_HEIGHT = heightOf(comparedChartsOf(NO_POWER, 0, null, null));

interface DaysProps {
  /** Where each of them begins, and at last, where the week ends. */
  starts: readonly number[];
  view: Span;
  period: Period;
  site: Site;
  today: string;
}

/** With less of the width than this, a day has no room for its name. The heading has it as well. */
const LEAST_PART = 0.08;

/** The visible days below the charts of a week. Each leads to its own screen. */
function DaysBelow({ starts, view, period, site, today }: DaysProps) {
  const addressOf = useAddress(site);
  return (
    <ol className={styles.days} aria-label="この週の日">
      {starts.slice(0, -1).map((start, index) => {
        const date = addDays(period.from, index);
        const { day, weekdayName } = partsOf(date);
        const end = starts[index + 1] ?? start;
        const { from, width } = visiblePart(partOf(view, start), partOf(view, end));
        if (width < LEAST_PART) return null;
        const text = (
          <>
            <span className={styles.day}>{day}</span>
            <span>{weekdayName}</span>
          </>
        );
        return (
          <li key={date} style={{ left: leftAt(from), width: widthOf(width) }}>
            {date <= today ? (
              <Link to={addressOf({ kind: 'day', date })} aria-label={`${formatDay(date)}を表示`}>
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
