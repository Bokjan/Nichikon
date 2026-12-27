import { memo, useMemo } from 'react';
import type { Power, Site } from '../api/client';
import { PERCENT_SCALE, powerScale, signedPowerScale, visibleTicks } from '../charts/axis';
import { NoCharts, stackHeight } from '../charts/parts';
import { type Chart, Stack } from '../charts/Stack';
import { type Switches, useSwitches } from '../charts/switches';
import { useZoom, type Zoom } from '../charts/useZoom';
import { ZoomBar } from '../charts/ZoomBar';
import { BOTH_WAYS, inKw, inSignedKw, meaningsOf, rowsAt } from '../energy/curves';
import {
  firstMeasured,
  lastMeasured,
  limitsOf,
  longestSpanText,
  spanText,
  stepText,
  timeAt,
} from '../energy/power';
import { formatMinute, withUnit } from '../format';
import { ErrorBoundary } from '../ui/ErrorBoundary';
import ui from '../ui/ui.module.css';
import { useWide } from '../ui/useWide';
import styles from './Curves.module.css';
import { describeCurves } from './day';
import type { Today } from './useToday';

/** Heights of the charts in rem. On a wide screen, there is more room than on the way down a phone. */
const POWER_HEIGHT = { narrow: 12, wide: 15 };
const GRID_HEIGHT = 5.5;
const CHARGE_HEIGHT = 7.25;
/** On a dashboard, the least of each, so that all of it still fits on the smallest one. */
const LEAST_HEIGHTS = [7, 3.5, 4.5] as const;
/** So many hours are written there: each third one. */
const DASHBOARD_TICKS = 8;

interface Props {
  power: Today['power'];
  site: Site;
  /** The present minute. */
  now: number;
  /** Whether they take all of the height that is left on a dashboard. */
  isFilling?: boolean;
}

/**
 * The course of the day: what was generated and used, what was bought and sold, and the charge of the battery. The
 * power of the battery is only among the values of a moment: the charge already shows when it goes up and down.
 */
export const Curves = memo(function Curves(props: Props) {
  const { power: part, site, now, isFilling = false } = props;
  const { value: power, asOf, hasFailed } = part;
  // Ends with the day.
  const zoom = useZoom(power?.start ?? '');
  const switches = useSwitches();
  const powerHeight = useWide() ? POWER_HEIGHT.wide : POWER_HEIGHT.narrow;
  const heights = useMemo(
    () => (isFilling ? LEAST_HEIGHTS : ([powerHeight, GRID_HEIGHT, CHARGE_HEIGHT] as const)),
    [isFilling, powerHeight],
  );
  /** With the hours below them. */
  const height = stackHeight(heights);
  return (
    <section aria-labelledby="curves" className={isFilling ? styles.filling : undefined}>
      <div className={ui.head}>
        <h2 id="curves" className={ui.title}>
          今日の推移
        </h2>
        {asOf !== null && (
          <p className={ui.remark}>{withUnit(formatMinute(asOf, site.timezone), '時点')}</p>
        )}
        <ZoomBar
          zoom={zoom}
          spanText={(span) => (power ? spanText(span, limitsOf(power).start, site.timezone) : '')}
          longest={longestSpanText()}
          isOn={power !== null && firstMeasured(power) !== null}
        />
      </div>
      <ErrorBoundary
        fallback={
          <NoCharts
            text="グラフを表示できません。画面を再読み込みしてください。"
            {...{ height, isFilling }}
          />
        }
      >
        {power ? (
          <Charts
            {...{ heights, height, isFilling }}
            power={power}
            zoom={zoom}
            switches={switches}
            timeZone={site.timezone}
            now={now}
          />
        ) : (
          <NoCharts
            text={hasFailed ? '今日の推移を取得できません。自動でもう一度試します。' : ''}
            {...{ height, isFilling }}
          />
        )}
      </ErrorBoundary>
    </section>
  );
});

const MINUTE_MS = 60_000;

interface ChartsProps {
  /** Of each chart, and of all of them with their legends. */
  heights: readonly [number, number, number];
  height: number;
  isFilling: boolean;
  power: Power;
  zoom: Zoom;
  switches: Switches;
  timeZone: string;
  now: number;
}

function Charts(props: ChartsProps) {
  const { heights, height, isFilling, power, zoom, switches, timeZone, now } = props;
  const { start, end } = limitsOf(power);
  const length = (end - start) / MINUTE_MS;
  // Only something new may draw the charts again, and not the finger that slides over them.
  const ticks = useMemo(() => {
    const view = zoom.span ?? { from: 0, to: length };
    return visibleTicks(start, end, timeZone, view, [], isFilling ? DASHBOARD_TICKS : undefined);
  }, [start, end, timeZone, zoom.span, length, isFilling]);
  const charts = useMemo((): Chart[] => {
    const { pv_power_w, house_power_w, soc_percent } = power;
    const grid = BOTH_WAYS.grid.of(power);
    const meaning = meaningsOf(power);
    return [
      {
        keys: [
          { place: 'solar', name: '発電' },
          { place: 'house', name: '消費' },
        ],
        unit: 'kW',
        height: heights[0],
        series: [
          { color: '--solar', values: inKw(pv_power_w), isArea: true, meaning: meaning.power },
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
        height: heights[1],
        series: [
          {
            ...BOTH_WAYS.grid.colors,
            ...{ values: inSignedKw(grid), isArea: true, meaning: meaning.power },
          },
        ],
        scaleOf: (from, to, { side }) => signedPowerScale(grid.slice(from, to), side),
      },
      {
        keys: [{ place: 'battery', name: '蓄電池の残量' }],
        unit: '%',
        height: heights[2],
        series: [
          { color: '--battery', values: soc_percent, isArea: true, meaning: meaning.charge },
        ],
        // How full it is can only be seen between empty and full.
        scaleOf: () => PERCENT_SCALE,
      },
    ];
  }, [power, heights]);
  const summary = useMemo(() => describeCurves(power, timeZone), [power, timeZone]);

  const first = firstMeasured(power);
  const last = lastMeasured(power);
  if (first === null || last === null)
    return <NoCharts text={summary} {...{ height, isFilling }} />;
  return (
    <>
      <p className={ui.hidden}>{summary}</p>
      <Stack
        {...{ charts, switches, zoom, ticks, length, isFilling }}
        first={(timeAt(power, first) - start) / MINUTE_MS}
        last={(timeAt(power, last) - start) / MINUTE_MS}
        stepMinutes={power.step_s / 60}
        timeOf={(index) => stepText(power, index, timeZone)}
        rowsAt={(index) => rowsAt(power, index)}
        spanText={(span) => spanText(span, start, timeZone)}
        longestSpan={longestSpanText()}
        present={(now - start) / MINUTE_MS}
      />
    </>
  );
}
