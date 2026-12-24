import { memo, useMemo } from 'react';
import { Link } from 'react-router';
import type { Power, Site } from '../api/client';
import {
  dayStarts,
  dayTicks,
  PERCENT_SCALE,
  powerScale,
  signedPowerScale,
  type Tick,
} from '../charts/axis';
import { leftAt, widthOf } from '../charts/geometry';
import { type Chart, NoCharts, Stack, stackHeight } from '../charts/Stack';
import { inKw, inSignedKw, meaningsOf, rowsAt } from '../energy/curves';
import {
  describePower,
  firstMeasured,
  isAveraged,
  lastMeasured,
  limitsOf,
  stepText,
} from '../energy/power';
import { addDays, formatDay, partsOf } from '../format';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import styles from './Charts.module.css';
import { shortMomentText } from './notes';
import { addressOf, KINDS, type Period } from './period';
import type { PeriodData } from './usePeriod';

const MINUTE_MS = 60_000;

/** Heights in rem. The last one has the hours of a day below it. */
const HEIGHTS = [11, 8.5, 8.5, 7.25] as const;
const HEIGHT = stackHeight(HEIGHTS);

interface CourseProps {
  data: PeriodData;
  /** The curves of the period before, for as long as those of this one are not there. */
  picture: Power | null;
  site: Site;
  now: number;
  today: string;
}

/** The course of the period, or why it is not there. */
export const Course = memo(function Course({ data, picture, site, now, today }: CourseProps) {
  const { period, power: part } = data;
  const { value: power, asOf, hasFailed } = part;
  const shared = { site, now, today };
  const isWaiting = power === null;
  const curves = power ?? (hasFailed ? null : picture);
  return (
    <section aria-labelledby="course">
      <div className={styles.titles}>
        <h2 id="course" className={styles.title}>
          推移
        </h2>
        {power && isAveraged(power) && (
          <p className={styles.remark}>
            {power.step_s < 3600 ? `${power.step_s / 60} 分` : `${power.step_s / 3600} 時間`}
            ごとの平均
          </p>
        )}
        {asOf !== null && (
          <p className={styles.remark}>{shortMomentText(asOf, site.timezone, period)} 時点</p>
        )}
      </div>
      <ErrorBoundary
        address={`${period.kind} ${period.from}`}
        fallback={
          <NoCharts text="グラフを表示できません。画面を再読み込みしてください。" height={HEIGHT} />
        }
      >
        {curves ? (
          // The same element for both, so that the canvases stay.
          <div className={styles.course}>
            {/* A picture is only to look at. Its values are of another time. */}
            <div
              className={isWaiting ? styles.picture : undefined}
              aria-hidden={isWaiting || undefined}
              inert={isWaiting}
            >
              <Charts power={curves} period={period} {...shared} />
            </div>
            {isWaiting && <p className={styles.loading}>読み込んでいます…</p>}
          </div>
        ) : hasFailed ? (
          <NoCharts text="推移を取得できません。自動でもう一度試します。" height={HEIGHT} />
        ) : (
          <div className={styles.course}>
            <NoCharts text="" height={HEIGHT} />
            <p className={styles.loading}>読み込んでいます…</p>
          </div>
        )}
      </ErrorBoundary>
    </section>
  );
});

interface Props {
  power: Power;
  period: Period;
  site: Site;
  now: number;
  today: string;
}

/** Four charts below each other, with the same time axis. */
function Charts({ power, period, site, now, today }: Props) {
  const { timezone: timeZone } = site;
  const { start, end } = limitsOf(power);
  const isWeek = period.kind === 'week';
  const length = (end - start) / MINUTE_MS;
  // Only something new may draw the charts again, and not the finger that slides over them.
  const charts = useMemo(() => chartsOf(power), [power]);
  const ticks = useMemo(
    (): Tick[] =>
      isWeek
        ? dayStarts(start, end, timeZone, 7).map((at) => ({ at, label: '' }))
        : dayTicks(start, end, timeZone, 6),
    [start, end, timeZone, isWeek],
  );
  const summary = useMemo(
    () => describePower(power, (index) => stepText(power, index, timeZone, isWeek)),
    [power, timeZone, isWeek],
  );
  const first = firstMeasured(power);
  const last = lastMeasured(power);
  if (first === null || last === null) {
    const text = `${KINDS[period.kind].self}の電力と残量の測定値はありません。`;
    return <NoCharts text={text} height={HEIGHT} />;
  }
  return (
    <>
      <p className={styles.hidden}>{summary}</p>
      <Stack
        {...{ charts, ticks, length, first, last }}
        stepMinutes={power.step_s / 60}
        hasHours={!isWeek}
        hasTickLines
        timeOf={(index) => stepText(power, index, timeZone, isWeek)}
        rowsAt={(index) => rowsAt(power, index, true)}
        present={start <= now && now < end ? (now - start) / (end - start) : null}
      />
      {isWeek && <Days {...{ ticks, length, period, site, today }} />}
    </>
  );
}

function chartsOf(power: Power): Chart[] {
  const meaning = meaningsOf(power);
  const { pv_power_w, house_power_w, grid_power_w, battery_power_w, soc_percent } = power;
  const shape = { isArea: true, meaning: meaning.power };
  return [
    {
      keys: [
        { place: 'solar', name: '発電' },
        { place: 'house', name: '消費' },
      ],
      unit: 'kW',
      height: HEIGHTS[0],
      series: [
        { color: '--solar', values: inKw(pv_power_w), ...shape },
        { color: '--house', values: inKw(house_power_w), meaning: meaning.power },
      ],
      scale: powerScale([pv_power_w, house_power_w]),
    },
    {
      keys: [{ place: 'grid', name: '上が売電、下が買電' }],
      unit: 'kW',
      height: HEIGHTS[1],
      series: [{ color: '--grid', values: inSignedKw(grid_power_w), ...shape }],
      scale: signedPowerScale(grid_power_w),
    },
    {
      keys: [{ place: 'battery', name: '上が充電、下が放電' }],
      unit: 'kW',
      height: HEIGHTS[2],
      series: [{ color: '--battery', values: inSignedKw(battery_power_w), ...shape }],
      scale: signedPowerScale(battery_power_w),
    },
    {
      keys: [{ place: 'battery', name: '蓄電池の残量' }],
      unit: '%',
      height: HEIGHTS[3],
      series: [{ color: '--battery', values: soc_percent, isArea: true, meaning: meaning.charge }],
      scale: PERCENT_SCALE,
    },
  ];
}

interface DaysProps {
  ticks: readonly Tick[];
  length: number;
  period: Period;
  site: Site;
  today: string;
}

/** The days below the charts of a week. Each leads to its own screen, where it has every minute. */
function Days({ ticks, length, period, site, today }: DaysProps) {
  return (
    <ol className={styles.days} aria-label="この週の日">
      {ticks.slice(0, -1).map(({ at }, index) => {
        const date = addDays(period.from, index);
        const { day, weekdayName } = partsOf(date);
        const width = (ticks[index + 1]?.at ?? length) - at;
        const text = (
          <>
            <span className={styles.day}>{day}</span>
            <span>{weekdayName}</span>
          </>
        );
        return (
          <li key={date} style={{ left: leftAt(at / length), width: widthOf(width / length) }}>
            {date <= today ? (
              <Link
                to={addressOf(site.id, { kind: 'day', date })}
                aria-label={`${formatDay(date)}を表示`}
              >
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
