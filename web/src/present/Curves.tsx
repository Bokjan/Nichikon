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
import { formatMinute } from '../format';
import { useWide } from '../layout/useWide';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import ui from '../ui/ui.module.css';
import { describeCurves } from './day';
import type { Today } from './useToday';

/** Heights of the charts in rem. On a wide screen, there is more room than on the way down a phone. */
const POWER_HEIGHT = { narrow: 12, wide: 15 };
const GRID_HEIGHT = 5.5;
const CHARGE_HEIGHT = 7.25;

interface Props {
  power: Today['power'];
  site: Site;
  /** The present minute. */
  now: number;
}

/**
 * The course of the day: what was generated and used, what was sold and bought, and the charge of the battery. The
 * power of the battery is only among the values of a moment: the charge already shows when it goes up and down.
 */
export const Curves = memo(function Curves({ power: part, site, now }: Props) {
  const { value: power, asOf, hasFailed } = part;
  // Ends with the day.
  const zoom = useZoom(power?.start ?? '');
  const switches = useSwitches();
  const powerHeight = useWide() ? POWER_HEIGHT.wide : POWER_HEIGHT.narrow;
  /** With the hours below them. */
  const height = stackHeight([powerHeight, GRID_HEIGHT, CHARGE_HEIGHT]);
  return (
    <section aria-labelledby="curves">
      <div className={ui.head}>
        <h2 id="curves" className={ui.title}>
          今日の推移
        </h2>
        {asOf !== null && (
          <p className={ui.remark}>{formatMinute(asOf, site.timezone)}&nbsp;時点</p>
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
          <NoCharts text="グラフを表示できません。画面を再読み込みしてください。" height={height} />
        }
      >
        {power ? (
          <Charts
            powerHeight={powerHeight}
            height={height}
            power={power}
            zoom={zoom}
            switches={switches}
            timeZone={site.timezone}
            now={now}
          />
        ) : (
          <NoCharts
            text={hasFailed ? '今日の推移を取得できません。自動でもう一度試します。' : ''}
            height={height}
          />
        )}
      </ErrorBoundary>
    </section>
  );
});

const MINUTE_MS = 60_000;

interface ChartsProps {
  powerHeight: number;
  /** Of all of them. */
  height: number;
  power: Power;
  zoom: Zoom;
  switches: Switches;
  timeZone: string;
  now: number;
}

function Charts(props: ChartsProps) {
  const { powerHeight, height, power, zoom, switches, timeZone, now } = props;
  const { start, end } = limitsOf(power);
  const length = (end - start) / MINUTE_MS;
  // Only something new may draw the charts again, and not the finger that slides over them.
  const ticks = useMemo(
    () => visibleTicks(start, end, timeZone, zoom.span ?? { from: 0, to: length }),
    [start, end, timeZone, zoom.span, length],
  );
  const charts = useMemo((): Chart[] => {
    const { pv_power_w, house_power_w, grid_power_w, soc_percent } = power;
    const meaning = meaningsOf(power);
    return [
      {
        keys: [
          { place: 'solar', name: '発電' },
          { place: 'house', name: '消費' },
        ],
        unit: 'kW',
        height: powerHeight,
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
        height: GRID_HEIGHT,
        series: [
          {
            ...BOTH_WAYS.grid.colors,
            ...{ values: inSignedKw(grid_power_w), isArea: true, meaning: meaning.power },
          },
        ],
        scaleOf: (from, to, { side }) => signedPowerScale(grid_power_w.slice(from, to), side),
      },
      {
        keys: [{ place: 'battery', name: '蓄電池の残量' }],
        unit: '%',
        height: CHARGE_HEIGHT,
        series: [
          { color: '--battery', values: soc_percent, isArea: true, meaning: meaning.charge },
        ],
        // How full it is can only be seen between empty and full.
        scaleOf: () => PERCENT_SCALE,
      },
    ];
  }, [power, powerHeight]);
  const summary = useMemo(() => describeCurves(power, timeZone), [power, timeZone]);

  const first = firstMeasured(power);
  const last = lastMeasured(power);
  if (first === null || last === null) return <NoCharts text={summary} height={height} />;
  return (
    <>
      <p className={ui.hidden}>{summary}</p>
      <Stack
        {...{ charts, switches, zoom, ticks, length }}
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
