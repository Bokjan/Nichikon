import { memo, useMemo } from 'react';
import type { Power, Site } from '../api/client';
import { dayTicks, PERCENT_SCALE, powerScale } from '../charts/axis';
import { type Chart, NoCharts, Stack, stackHeight } from '../charts/Stack';
import { inKw, meaningsOf, rowsAt } from '../energy/curves';
import { firstMeasured, lastMeasured, limitsOf, stepText } from '../energy/power';
import { formatMinute } from '../format';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import styles from './Curves.module.css';
import { describeCurves } from './day';
import type { Today } from './useToday';

/** Heights of the charts in rem, with their hours. */
const POWER_HEIGHT = 12;
const CHARGE_HEIGHT = 7.25;
const HEIGHT = stackHeight([POWER_HEIGHT, CHARGE_HEIGHT]);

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
        fallback={
          <NoCharts text="グラフを表示できません。画面を再読み込みしてください。" height={HEIGHT} />
        }
      >
        {power ? (
          <Charts power={power} timeZone={site.timezone} now={now} />
        ) : (
          <NoCharts
            text={hasFailed ? '今日の推移を取得できません。自動でもう一度試します。' : ''}
            height={HEIGHT}
          />
        )}
      </ErrorBoundary>
    </section>
  );
});

const MINUTE_MS = 60_000;

function Charts({ power, timeZone, now }: { power: Power; timeZone: string; now: number }) {
  const { start, end } = limitsOf(power);
  // Only something new may draw the charts again, and not the finger that slides over them.
  const ticks = useMemo(() => dayTicks(start, end, timeZone, 6), [start, end, timeZone]);
  const charts = useMemo((): Chart[] => {
    const { pv_power_w, house_power_w, soc_percent } = power;
    const meaning = meaningsOf(power);
    return [
      {
        keys: [
          { place: 'solar', name: '発電' },
          { place: 'house', name: '消費' },
        ],
        unit: 'kW',
        height: POWER_HEIGHT,
        series: [
          { color: '--solar', values: inKw(pv_power_w), isArea: true, meaning: meaning.power },
          { color: '--house', values: inKw(house_power_w), meaning: meaning.power },
        ],
        scale: powerScale([pv_power_w, house_power_w]),
      },
      {
        keys: [{ place: 'battery', name: '蓄電池の残量' }],
        unit: '%',
        height: CHARGE_HEIGHT,
        series: [
          { color: '--battery', values: soc_percent, isArea: true, meaning: meaning.charge },
        ],
        scale: PERCENT_SCALE,
      },
    ];
  }, [power]);
  const summary = useMemo(() => describeCurves(power, timeZone), [power, timeZone]);

  const first = firstMeasured(power);
  const last = lastMeasured(power);
  if (first === null || last === null) return <NoCharts text={summary} height={HEIGHT} />;
  return (
    <>
      <p className={styles.hidden}>{summary}</p>
      <Stack
        {...{ charts, ticks, first, last }}
        length={(end - start) / MINUTE_MS}
        stepMinutes={power.step_s / 60}
        timeOf={(index) => stepText(power, index, timeZone)}
        rowsAt={(index) => rowsAt(power, index)}
        present={(now - start) / (end - start)}
      />
    </>
  );
}
