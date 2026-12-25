import { useMemo } from 'react';
import type { EnergyItem } from '../../api/client';
import { energyScale, INTERVALS_OF_HOUR } from '../../charts/axis';
import { HOURS_HEIGHT, leftAt, PLOT, widthOf } from '../../charts/geometry';
import { PlainLines } from '../../charts/PlainBars';
import { NoCharts } from '../../charts/parts';
import { formatEnergy, withUnit } from '../../format';
import ui from '../../ui/ui.module.css';
import { type Average, averageOf, highestOf, isStarted, LEAST_DAYS } from '../details/average';
import { hoursText, hourText } from '../details/hoursText';
import { HOURS } from '../details/knownHours';
import { useDayHours } from '../details/useDayHours';
import charts from './Charts.module.css';
import type { Content } from './content';
import styles from './Report.module.css';

const SHOWN = [
  { place: 'solar', name: '発電', of: (item: EnergyItem) => item.pv_wh },
  { place: 'house', name: '消費', of: (item: EnergyItem) => item.house_wh },
  { place: 'grid', name: '買電', of: (item: EnergyItem) => item.bought_wh },
] as const;

const NOTHING = { value: null, time: null, asOf: null, hasFailed: true };

const TICKS = [0, 3, 6, 9, 12, 15, 18, 21, 24];

/** What there was at each hour of the clock on average. */
export function AverageDay({ data, site, limits, period }: Content) {
  const { places } = useDayHours(period, data.hours ?? NOTHING, limits, site);
  const averages = useMemo(
    () =>
      places && SHOWN.map((one) => ({ ...one, average: averageOf(places, one.of, () => true) })),
    [places],
  );
  const some = averages?.filter(({ average }) => isStarted(average)) ?? [];
  const enough = withUnit(LEAST_DAYS, '日分');
  return (
    <section aria-labelledby="average" className={ui.card} data-wide>
      <div className={ui.head}>
        <h2 id="average" className={ui.title}>
          平均的な一日
        </h2>
        <p className={`${charts.legend} ${styles.aside}`} aria-hidden="true">
          {SHOWN.map(({ place, name }) => (
            <span key={name} data-place={place}>
              {name}
            </span>
          ))}
        </p>
      </div>
      {some.length > 0 ? (
        <>
          <Chart averages={some} />
          <p className={styles.note}>
            {textOf(some)}
            {withUnit(1, '時間')}ごとの電力量（kWh）の平均です。
            {places?.some((place) =>
              place.some(({ known }) => known === 'partly' || known === 'nothing'),
            ) && '量が分からない時間は除いています。'}
            {some.some(({ average }) => average.values.includes(null)) &&
              `${enough}に満たない時刻は表示していません。`}
          </p>
        </>
      ) : (
        <NoCharts
          text={
            averages
              ? `電力量が分かる日が${withUnit(LEAST_DAYS, '日')}に満たないため、表示できません。`
              : '取得できません。自動でもう一度試します。'
          }
          height={6}
        />
      )}
    </section>
  );
}

type Averages = readonly ((typeof SHOWN)[number] & { readonly average: Average })[];

/** When there usually is the most of each. Only of what stands out. */
function textOf(averages: Averages): string {
  const all = averages.flatMap(({ name, average }) => {
    const highest = highestOf(average);
    if (!highest) return [];
    return [`${name}が${hoursText(highest.hours)}（${inKwh(highest.value)}）`];
  });
  return all.length === 0 ? '' : `最も多い時間帯は、${all.join('、')}です。`;
}

const inKwh = (value: number | null) => withUnit(formatEnergy(value), 'kWh');

/** Lines in steps, since nothing is known of the way from one hour to the next. */
function Chart({ averages }: { averages: Averages }) {
  const scale = energyScale(
    averages.map(({ average }) => average.values),
    INTERVALS_OF_HOUR,
  );
  /** From the top, in a picture that is as high as the scale. */
  const heightOf = (value: number) => scale.max - value / 1000;
  const lineOf = ({ values }: Average) =>
    values
      .map((value, hour) => {
        if (value === null) return '';
        const isStart = (values[hour - 1] ?? null) === null;
        return `${isStart ? 'M' : 'L'}${hour} ${heightOf(value)}H${hour + 1}`;
      })
      .join('');
  const areaOf = ({ values }: Average) =>
    values
      .map((value, hour) =>
        value === null ? '' : `M${hour} ${scale.max}V${heightOf(value)}H${hour + 1}V${scale.max}z`,
      )
      .join('');
  const [top, bottom] = [PLOT.top, HOURS_HEIGHT];
  return (
    <>
      <div className={charts.chart} aria-hidden="true">
        <PlainLines {...{ scale, top, bottom }} />
        <svg
          viewBox={`0 0 ${HOURS} ${scale.max}`}
          preserveAspectRatio="none"
          style={{
            ...{ left: leftAt(0), width: widthOf(1) },
            ...{ top: `${top}rem`, height: `calc(100% - ${top + bottom}rem)` },
          }}
          aria-hidden="true"
        >
          {averages.map(({ place, average }) => (
            <g key={place} data-place={place}>
              {place === 'solar' && <path className={charts.area} d={areaOf(average)} />}
              <path className={charts.line} d={lineOf(average)} />
            </g>
          ))}
        </svg>
        {TICKS.map((hour) => (
          <span key={hour} className={charts.tick} style={{ left: leftAt(hour / HOURS) }}>
            {withUnit(hour, '時')}
          </span>
        ))}
      </div>
      {/* A table would be as high as its rows, whatever is said of its height. */}
      <div className={ui.hidden}>
        <table>
          <caption>時刻ごとの平均</caption>
          <thead>
            <tr>
              <th scope="col">時刻</th>
              {averages.map(({ name }) => (
                <th key={name} scope="col">
                  {name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {Array.from({ length: HOURS }, (_, hour) => (
              <tr key={hourText(hour)}>
                <th scope="row">{hourText(hour)}</th>
                {averages.map(({ name, average }) => (
                  <td key={name}>{inKwh(average.values[hour] ?? null)}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
