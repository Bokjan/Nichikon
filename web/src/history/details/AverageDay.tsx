import { useMemo } from 'react';
import type { EnergyItem } from '../../api/client';
import { energyScale, powerScale } from '../../charts/axis';
import { BarStack, type BarsOf } from '../../charts/BarStack';
import { leftAt, PLOT, widthOf } from '../../charts/geometry';
import type { Color } from '../../charts/option';
import { inWords, NoCharts, Readout, type Row, stackHeight } from '../../charts/parts';
import { formatEnergy, tight, withUnit } from '../../format';
import { KINDS, type Period } from '../period';
import { type Average, averageOf, isWeekend, LEAST_DAYS } from './average';
import styles from './Details.module.css';
import { hourText } from './hoursText';
import { HOURS } from './knownHours';
import { Loading } from './parts';
import type { DayHours } from './useDayHours';

/** In rem. */
const HEIGHTS = [8, 8] as const;
const HEIGHT = stackHeight(HEIGHTS) + 1.5;

const SHOWN = [
  { place: 'house', color: '--house', name: '消費', of: (item) => item.house_wh },
  { place: 'solar', color: '--solar', name: '発電', of: (item) => item.pv_wh },
] as const satisfies readonly {
  place: Row['place'];
  color: Color;
  name: string;
  of: (item: EnergyItem) => number | null;
}[];

/** What was usual at each hour of the clock, on weekdays and on weekends. */
export function AverageDay({ period, hours }: { period: Period; hours: DayHours }) {
  const { places, hasFailed } = hours;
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
  return <Averages {...{ period, averages }} hasUnknown={hasUnknown === true} />;
}

interface Pair {
  readonly weekdays: Average;
  readonly weekends: Average;
}

const isKnown = ({ values }: Average) => values.some((value) => value !== null);

interface AveragesProps {
  period: Period;
  averages: readonly Pair[];
  /** Whether there are hours that are left out. */
  hasUnknown: boolean;
}

function Averages({ period, averages, hasUnknown }: AveragesProps) {
  const charts = useMemo(() => averages.map(chartOf), [averages]);
  const days = (of: (pair: Pair) => Average) => Math.max(...averages.map((pair) => of(pair).days));
  const [weekdays, weekends] = [days((pair) => pair.weekdays), days((pair) => pair.weekends)];
  if (!averages.some((pair) => isKnown(pair.weekdays))) {
    return (
      <NoCharts
        text={`平日が ${withUnit(LEAST_DAYS, '日分')}以上そろうと、表示します。`}
        height={HEIGHT}
      />
    );
  }
  const rowsAt = (hour: number): Row[] =>
    averages.flatMap(({ weekdays, weekends }, index) => {
      const { place, name } = SHOWN[index] ?? SHOWN[0];
      const row = (average: Average, when: string) => {
        const value = average.values[hour] ?? null;
        return { place, name: `${name}（${when}）`, value: withUnit(formatEnergy(value), 'kWh') };
      };
      return [row(weekdays, '平日'), ...(isKnown(weekends) ? [row(weekends, '土日')] : [])];
    });
  return (
    <>
      <p className={styles.text}>{textOf(averages[0])}</p>
      <BarStack
        axis={`average ${period.kind} ${period.from}`}
        charts={charts}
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
        readout={(hour) => <Readout time={hourText(hour)} rows={rowsAt(hour)} isOfBars />}
        open={() => {}}
        canOpen={() => false}
      />
      <p className={styles.hours} aria-hidden="true">
        {[0, 6, 12, 18, 24].map((hour) => (
          <span key={hour} style={{ left: leftAt(hour / HOURS), width: widthOf(0) }}>
            {tight(hour, '時')}
          </span>
        ))}
      </p>
      <p className={styles.note}>
        {KINDS[period.kind].self}の平日 {withUnit(weekdays, '日分')}と土日{' '}
        {withUnit(weekends, '日分')}の、{withUnit(1, '時間')}ごとの平均です。祝日は平日に数えます。
        {weekends < LEAST_DAYS &&
          `土日は ${withUnit(LEAST_DAYS, '日分')}に満たないため、示しません。`}
        {hasUnknown && '量が分からない時間は除いています。'}
      </p>
    </>
  );
}

/** At 6, 12 and 18 o'clock. */
const LINES = [6, 12, 18];

function chartOf({ weekdays, weekends }: Pair, index: number): BarsOf {
  const { place, color, name } = SHOWN[index] ?? SHOWN[0];
  const inKwh = ({ values }: Average) => values.map((value) => value && value / 1000);
  const hasWeekends = isKnown(weekends);
  const all = [weekdays.values, ...(hasWeekends ? [weekends.values] : [])];
  return {
    keys: [{ place, name: `${name}（平日）` }],
    ...(hasWeekends && { pale: { place, name: '土日' } }),
    ...{ unit: 'kWh', height: HEIGHTS[index] ?? 0, write: String },
    series: [
      { color, values: inKwh(weekdays) },
      ...(hasWeekends ? [{ color, values: inKwh(weekends), isPale: true }] : []),
    ],
    // As much in an hour as so many kW all of the time, and mostly less than one.
    scale:
      Math.max(...all.flat().map((value) => value ?? 0)) > 4000
        ? energyScale(all)
        : powerScale(all),
  };
}

/** When the most is used, for everybody to read. */
function textOf(pair: Pair | undefined): string {
  const most = (average: Average | undefined) => {
    const values = average?.values.map((value) => value ?? 0) ?? [];
    const highest = Math.max(...values);
    return highest > 0
      ? `${hourText(values.indexOf(highest))}（${withUnit(formatEnergy(highest), 'kWh')}）`
      : null;
  };
  const [weekdays, weekends] = [most(pair?.weekdays), most(pair?.weekends)];
  if (weekdays === null) return '';
  return `消費が最も多い時間は、平日が ${weekdays}${weekends ? `、土日が ${weekends}` : ''}です。`;
}
