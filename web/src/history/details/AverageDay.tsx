import { useMemo } from 'react';
import type { EnergyItem } from '../../api/client';
import { powerScale } from '../../charts/axis';
import { BarStack, type BarsOf } from '../../charts/BarStack';
import { leftAt, PLOT, widthOf } from '../../charts/geometry';
import type { Color } from '../../charts/option';
import { inWords, NoCharts, Readout, type Row, roomFor, stackHeight } from '../../charts/parts';
import type { Switches } from '../../charts/switches';
import { formatEnergy, withUnit } from '../../format';
import { KINDS, type Period } from '../period';
import {
  type Average,
  averageOf,
  highestOf,
  isComplete,
  isStarted,
  isWeekend,
  LEAST_DAYS,
} from './average';
import styles from './Details.module.css';
import { hoursText, hourText } from './hoursText';
import { HOURS } from './knownHours';
import { Loading } from './parts';
import type { DayHours } from './useDayHours';

const SHOWN = [
  { place: 'house', color: '--house', name: '消費', height: 8, of: (item) => item.house_wh },
  { place: 'solar', color: '--solar', name: '発電', height: 8, of: (item) => item.pv_wh },
] as const satisfies readonly {
  place: Row['place'];
  color: Color;
  name: string;
  /** In rem. */
  height: number;
  of: (item: EnergyItem) => number | null;
}[];

/** Of all of it, with the hours below the charts. */
const HEIGHT = stackHeight(SHOWN.map(({ height }) => height)) + 1.5;

interface Props {
  period: Period;
  hours: DayHours;
  /** What is off in the legends. */
  switches: Switches;
}

/** What was usual at each hour of the clock, on weekdays and on weekends. */
export function AverageDay({ period, hours, switches }: Props) {
  const { places, isOver, hasFailed } = hours;
  const averages = useMemo(
    () =>
      places &&
      SHOWN.map(({ of }) => ({
        weekdays: averageOf(places, of, (day) => !isWeekend(period.from, day)),
        weekends: averageOf(places, of, (day) => isWeekend(period.from, day)),
      })),
    [places, period.from],
  );
  if (!averages) return <Loading hasFailed={hasFailed} height={HEIGHT} />;
  const hasUnknown = places?.some((place) =>
    place.some(({ known }) => known === 'partly' || known === 'nothing'),
  );
  return <Averages {...{ period, averages, isOver, switches }} hasUnknown={hasUnknown === true} />;
}

interface Pair {
  readonly weekdays: Average;
  readonly weekends: Average;
}

const ENOUGH = withUnit(LEAST_DAYS, '日分');

/** The days of several amounts together, so that nothing is said to be from more days than it is. */
const mostOf = (all: readonly Average[]): Average => ({
  values: [],
  fewest: Math.min(...all.map(({ fewest }) => fewest)),
  most: Math.max(...all.map(({ most }) => most)),
});

/** 「21日分」, 「最大5日分」 if some hours have fewer. */
const daysText = ({ fewest, most }: Average) =>
  `${fewest < most ? '最大' : ''}${withUnit(most, '日分')}`;

interface AveragesProps {
  period: Period;
  averages: readonly Pair[];
  isOver: boolean;
  /** Whether there are hours that are left out. */
  hasUnknown: boolean;
  switches: Switches;
}

function Averages({ period, averages, isOver, hasUnknown, switches }: AveragesProps) {
  const charts = useMemo(() => averages.map(chartOf), [averages]);
  const [weekdays, weekends] = [
    mostOf(averages.map((pair) => pair.weekdays)),
    mostOf(averages.map((pair) => pair.weekends)),
  ];
  if (!isStarted(weekdays)) {
    const now = weekdays.most === 0 ? 'まだありません' : `${daysText(weekdays)}です`;
    const text = isOver
      ? `平日が${ENOUGH}に満たないため、表示できません。`
      : `平日が${ENOUGH}そろうと表示されます。今は${now}。`;
    return <NoCharts text={text} height={HEIGHT} />;
  }
  /** Some hours have enough days, and others do not. */
  const isPartial = [weekdays, weekends].some((days) => isStarted(days) && !isComplete(days));
  const rowsAt = (hour: number): Row[] =>
    averages.flatMap(({ weekdays, weekends }, index) => {
      const { place, name } = SHOWN[index] ?? SHOWN[0];
      const row = (average: Average, when: string) => {
        const value = average.values[hour] ?? null;
        return { place, name: `${name}（${when}）`, value: withUnit(formatEnergy(value), 'kWh') };
      };
      return [row(weekdays, '平日'), ...(isStarted(weekends) ? [row(weekends, '土日')] : [])];
    });
  const readingAt = (hour: number) => ({ time: hourText(hour), rows: rowsAt(hour) });
  const room = roomFor(Array.from({ length: HOURS }, (_, hour) => readingAt(hour)));
  return (
    <>
      <p className={styles.text}>
        {textOf(averages[0])}
        {isPartial &&
          (isOver
            ? `${ENOUGH}に満たない時刻は表示していません。`
            : `まだ途中です。${ENOUGH}そろった時刻から表示します。`)}
      </p>
      <BarStack
        axis={`average ${period.kind} ${period.from}`}
        {...{ charts, switches }}
        count={HOURS}
        first={0}
        last={HOURS - 1}
        lines={LINES}
        left={PLOT.left}
        present={null}
        label="時刻ごとの平均"
        help="矢印キーで時刻を選びます。"
        page={6}
        describe={(hour) => [hourText(hour), ...rowsAt(hour).map((row) => inWords(row))].join('、')}
        readout={(hour) => <Readout {...readingAt(hour)} room={room} isOfBars />}
        open={() => {}}
        canOpen={() => false}
      />
      <p className={styles.hours} aria-hidden="true">
        {[0, 6, 12, 18, 24].map((hour) => (
          <span key={hour} style={{ left: leftAt(hour / HOURS), width: widthOf(0) }}>
            {withUnit(hour, '時')}
          </span>
        ))}
      </p>
      <p className={styles.note}>
        {KINDS[period.kind].self}の平日{daysText(weekdays)}と土日{daysText(weekends)}の、
        {withUnit(1, '時間')}ごとの平均です。祝日は平日に含めています。
        {!isStarted(weekends) && `土日は${ENOUGH}に満たないため、表示していません。`}
        {hasUnknown && '量が分からない時間は除いています。'}
      </p>
    </>
  );
}

/** At 6, 12 and 18 o'clock. */
const LINES = [6, 12, 18];

function chartOf({ weekdays, weekends }: Pair, index: number): BarsOf {
  const { place, color, name, height } = SHOWN[index] ?? SHOWN[0];
  const inKwh = ({ values }: Average) => values.map((value) => value && value / 1000);
  const hasWeekends = isStarted(weekends);
  const all = [weekdays.values, ...(hasWeekends ? [weekends.values] : [])];
  return {
    keys: [{ place, name: `${name}（平日）` }],
    ...(hasWeekends && { pale: { place, name: '土日' } }),
    ...{ unit: 'kWh', height, write: String },
    series: [
      { color, values: inKwh(weekdays) },
      ...(hasWeekends ? [{ color, values: inKwh(weekends), isPale: true }] : []),
    ],
    // As much in an hour as so many kW all of the time, and mostly less than one.
    scaleOf: ({ has }) => powerScale(all.filter((_, index) => has[index])),
  };
}

/** When the most is used, for everybody to read. Empty if nothing stands out, or if that is not known yet. */
function textOf(pair: Pair | undefined): string {
  const most = (when: string, average: Average | undefined) => {
    const highest = average && highestOf(average);
    if (!highest) return [];
    const { hours, value } = highest;
    return [`${when}が${hoursText(hours)}（${withUnit(formatEnergy(value), 'kWh')}）`];
  };
  const all = [...most('平日', pair?.weekdays), ...most('土日', pair?.weekends)];
  return all.length === 0 ? '' : `消費が最も多い時間帯は、${all.join('、')}です。`;
}
