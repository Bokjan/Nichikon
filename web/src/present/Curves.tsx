import { lazy, memo, type ReactNode, Suspense, useMemo } from 'react';
import type { Power, Site } from '../api/client';
import { dayTicks, PERCENT_SCALE, powerScale, type Scale } from '../charts/axis';
import { HOURS_HEIGHT, leftAt, NO_HOURS_HEIGHT, PLOT } from '../charts/geometry';
import type { Series } from '../charts/option';
import { Probe } from '../charts/Probe';
import { formatMinute } from '../format';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import styles from './Curves.module.css';
import { describeCurves, firstMeasured, lastMeasured, limitsOf, valuesAt } from './day';
import type { Today } from './useToday';

const LineChart = lazy(() => import('../charts/LineChart'));

/** Heights of the charts in rem, with their hours. */
const POWER_HEIGHT = 12;
const CHARGE_HEIGHT = 7.25;

interface Props {
  power: Today['power'];
  site: Site;
  /** The present minute. */
  now: number;
}

/** The course of the day: what was generated and used, and below it the charge of the battery. */
export const Curves = memo(function Curves({ power: part, site, now }: Props) {
  const { value: power, asOf, hasFailed } = part;
  return (
    <section aria-labelledby="curves">
      <div className={styles.titles}>
        <h2 id="curves" className={styles.title}>
          今日の推移
        </h2>
        {asOf !== null && <p className={styles.asOf}>{formatMinute(asOf, site.timezone)} 時点</p>}
      </div>
      <ErrorBoundary
        fallback={<Empty text="グラフを表示できません。画面を再読み込みしてください。" />}
      >
        {power ? (
          <Charts power={power} timeZone={site.timezone} now={now} />
        ) : (
          <Empty text={hasFailed ? '今日の推移を取得できません。自動でもう一度試します。' : ''} />
        )}
      </ErrorBoundary>
    </section>
  );
});

const MINUTE_MS = 60_000;

function Charts({ power, timeZone, now }: { power: Power; timeZone: string; now: number }) {
  const { start, end } = limitsOf(power);
  const length = (end - start) / MINUTE_MS;
  const stepMinutes = power.step_s / 60;
  // Only something new may draw the charts again, and not the finger that slides over them.
  const charts = useMemo(() => {
    const inKw = (values: readonly (number | null)[]) =>
      values.map((value) => value && Math.max(value, 0) / 1000);
    const solar = inKw(power.pv_power_w);
    const house = inKw(power.house_power_w);
    return {
      ticks: dayTicks(start, end, timeZone, 6),
      scale: powerScale([power.pv_power_w, power.house_power_w]),
      flows: [
        { color: '--solar', values: solar, isArea: true },
        { color: '--house', values: house },
      ] satisfies Series[],
      charge: [{ color: '--battery', values: power.soc_percent, isArea: true }] satisfies Series[],
    };
  }, [power, start, end, timeZone]);
  const summary = useMemo(() => describeCurves(power, timeZone), [power, timeZone]);

  const first = firstMeasured(power);
  const last = lastMeasured(power);
  if (first === null || last === null) return <Empty text={summary} />;

  const describe = (index: number) => {
    const { time, solar, house, charge } = valuesAt(power, index, timeZone);
    return `${time}、発電 ${solar}、消費 ${house}、残量 ${charge}`;
  };
  const shared = { stepMinutes, ticks: charts.ticks };
  const present = (now - start) / (end - start);
  return (
    <>
      <p className={styles.hidden}>{summary}</p>
      <Probe
        label="時刻ごとの値"
        {...{ length, stepMinutes, first, last, describe }}
        readout={(index) => <Readout power={power} index={index} timeZone={timeZone} />}
      >
        {(index) => (
          <>
            <Legend names={[POWER_NAMES.solar, POWER_NAMES.house]} unit="kW" />
            <Plot
              height={POWER_HEIGHT}
              isNamed
              series={charts.flows}
              scale={charts.scale}
              {...{ index, length, stepMinutes, present }}
            >
              <LineChart {...shared} series={charts.flows} scale={charts.scale} hasHours={false} />
            </Plot>
            <Legend names={[POWER_NAMES.charge]} unit="%" />
            <Plot
              height={CHARGE_HEIGHT}
              hasHours
              series={charts.charge}
              scale={PERCENT_SCALE}
              {...{ index, length, stepMinutes, present }}
            >
              <LineChart {...shared} series={charts.charge} scale={PERCENT_SCALE} hasHours />
            </Plot>
          </>
        )}
      </Probe>
    </>
  );
}

const POWER_NAMES = {
  solar: { place: 'solar', name: '発電' },
  house: { place: 'house', name: '消費' },
  charge: { place: 'battery', name: '蓄電池の残量' },
};

function Legend({ names, unit }: { names: { place: string; name: string }[]; unit: string }) {
  return (
    <p className={styles.legend} aria-hidden="true">
      {names.map(({ place, name }) => (
        <span key={name} className={styles.key} data-place={place}>
          {name}
        </span>
      ))}
      <span className={styles.unit}>（{unit}）</span>
    </p>
  );
}

interface PlotProps {
  height: number;
  hasHours?: boolean;
  /** Whether the line at the present time has its name. */
  isNamed?: boolean;
  series: readonly Series[];
  scale: Scale;
  index: number | null;
  length: number;
  stepMinutes: number;
  /** Where the present time is on the axis, from 0 to 1. */
  present: number;
  children: ReactNode;
}

/**
 * A chart, with a dot on each of its lines at the selected step, and a line at the present time. A
 * curve that does not reach that has stopped.
 */
function Plot(props: PlotProps) {
  const { height, hasHours, isNamed, series, scale, index, length, stepMinutes, present } = props;
  const bottom = hasHours ? HOURS_HEIGHT : NO_HOURS_HEIGHT;
  const inner = height - PLOT.top - bottom;
  return (
    <div className={styles.plot} style={{ height: `${height}rem` }}>
      <Suspense>{props.children}</Suspense>
      <span
        className={styles.now}
        style={{ left: leftAt(present), top: `${PLOT.top}rem`, bottom: `${bottom}rem` }}
        aria-hidden="true"
      >
        {isNamed && '今'}
      </span>
      {index !== null &&
        series.map(({ color, values }) => {
          const value = values[index] ?? null;
          if (value === null) return null;
          const part = (index * stepMinutes) / length;
          return (
            <span
              key={color}
              className={styles.dot}
              style={{
                left: leftAt(part),
                top: `${PLOT.top + inner * (1 - value / scale.max)}rem`,
                background: `var(${color})`,
              }}
            />
          );
        })}
    </div>
  );
}

function Readout(props: { power: Power; index: number; timeZone: string }) {
  const { power, index, timeZone } = props;
  const { time, ...values } = valuesAt(power, index, timeZone);
  const rows = [
    { place: 'solar', name: '発電', value: values.solar },
    { place: 'house', name: '消費', value: values.house },
    { place: 'battery', name: '残量', value: values.charge },
  ];
  return (
    <>
      <p className={styles.time}>{time}</p>
      <table className={styles.values}>
        <tbody>
          {rows.map(({ place, name, value }) => (
            <tr key={name}>
              <td className={styles.key} data-place={place}>
                {name}
              </td>
              <td className={styles.value}>{value}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

/** As high as the charts, so that nothing moves when they come. */
function Empty({ text }: { text: string }) {
  return (
    <div className={styles.empty}>
      <p>{text}</p>
    </div>
  );
}
