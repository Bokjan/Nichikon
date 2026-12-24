import { memo, useMemo, useState } from 'react';
import { Link } from 'react-router';
import type { Power, Site } from '../api/client';
import {
  dayStarts,
  PERCENT_SCALE,
  powerScale,
  signedPowerScale,
  visibleTicks,
} from '../charts/axis';
import { leftAt, visiblePart, widthOf } from '../charts/geometry';
import { type Chart, NoCharts, Stack, stackHeight } from '../charts/Stack';
import { partOf, type Span } from '../charts/span';
import { useZoom, type Zoom } from '../charts/useZoom';
import { ZoomBar } from '../charts/ZoomBar';
import { inKw, inSignedKw, meaningsOf, rowsAt } from '../energy/curves';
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
import { addDays, formatDay, partsOf } from '../format';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import styles from './Charts.module.css';
import { shortMomentText } from './notes';
import { addressOf, KINDS, type Period } from './period';
import { type Days, type PeriodData, usePartOfWeek } from './usePeriod';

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
  /** Whether somebody is looking. */
  canFetch: boolean;
}

/** The course of the period, or why it is not there. */
export const Course = memo(function Course(props: CourseProps) {
  const { data, picture, site, now, today, canFetch } = props;
  const { timezone: timeZone } = site;
  const { period } = data;
  const { value: power, hasFailed } = data.power;
  const isWaiting = power === null;
  const curves = power ?? (hasFailed ? null : picture);
  const isWeek = period.kind === 'week';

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
  const { value: drawn, asOf } = isFine ? part : data.power;

  const isDrawn = power !== null && firstMeasured(power) !== null;
  return (
    <section aria-labelledby="course">
      <div className={styles.titles}>
        <h2 id="course" className={styles.title}>
          推移
        </h2>
        {drawn && isAveraged(drawn) && (
          <p className={styles.remark}>
            {drawn.step_s < 3600 ? `${drawn.step_s / 60} 分` : `${drawn.step_s / 3600} 時間`}
            ごとの平均
          </p>
        )}
        {asOf !== null && (
          <p className={styles.remark}>{shortMomentText(asOf, timeZone, period)} 時点</p>
        )}
        <ZoomBar
          zoom={zoom}
          spanText={(span) =>
            power ? spanText(span, limitsOf(power).start, timeZone, isWeek) : ''
          }
          longest={longestSpanText(isWeek)}
          isOn={isDrawn}
        />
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
              <Charts
                power={curves}
                drawn={drawn ?? curves}
                {...{ zoom, starts, period, site, now, today }}
              />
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
  /** Where the days of a week begin. */
  starts: readonly number[];
  period: Period;
  site: Site;
  now: number;
  today: string;
}

/** Four charts below each other, with the same time axis. */
function Charts({ power, drawn, zoom, starts, period, site, now, today }: Props) {
  const { timezone: timeZone } = site;
  const { start, end } = limitsOf(power);
  const isWeek = period.kind === 'week';
  const length = (end - start) / MINUTE_MS;
  // Only something new may draw the charts again, and not the finger that slides over them.
  const charts = useMemo(() => chartsOf(drawn), [drawn]);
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
  if (firstMeasured(power) === null) {
    const text = `${KINDS[period.kind].self}の電力と残量の測定値はありません。`;
    return <NoCharts text={text} height={HEIGHT} />;
  }
  return (
    <>
      <p className={styles.hidden}>{summary}</p>
      <Stack
        {...{ charts, zoom, ticks, length }}
        first={Math.min(...measured)}
        last={Math.max(...measured)}
        stepMinutes={drawn.step_s / 60}
        offset={(limitsOf(drawn).start - start) / MINUTE_MS}
        hasTickLines
        timeOf={(index) => stepText(drawn, index, timeZone, isWeek)}
        rowsAt={(index) => rowsAt(drawn, index, true)}
        spanText={(span) => spanText(span, start, timeZone, isWeek)}
        present={(now - start) / MINUTE_MS}
      />
      {isWeek && <DaysBelow {...{ starts, view, period, site, today }} />}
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
      scaleOf: (from, to) =>
        powerScale([pv_power_w.slice(from, to), house_power_w.slice(from, to)]),
    },
    {
      keys: [{ place: 'grid', name: '上が売電、下が買電' }],
      unit: 'kW',
      height: HEIGHTS[1],
      series: [{ color: '--grid', values: inSignedKw(grid_power_w), ...shape }],
      scaleOf: (from, to) => signedPowerScale(grid_power_w.slice(from, to)),
    },
    {
      keys: [{ place: 'battery', name: '上が充電、下が放電' }],
      unit: 'kW',
      height: HEIGHTS[2],
      series: [{ color: '--battery', values: inSignedKw(battery_power_w), ...shape }],
      scaleOf: (from, to) => signedPowerScale(battery_power_w.slice(from, to)),
    },
    {
      keys: [{ place: 'battery', name: '蓄電池の残量' }],
      unit: '%',
      height: HEIGHTS[3],
      series: [{ color: '--battery', values: soc_percent, isArea: true, meaning: meaning.charge }],
      // How full it is can only be seen between empty and full.
      scaleOf: () => PERCENT_SCALE,
    },
  ];
}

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
