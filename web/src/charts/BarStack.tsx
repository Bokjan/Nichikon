import { lazy, Suspense, useMemo } from 'react';
import type { Scale } from './axis';
import { BarProbe, type BarProbeProps } from './BarProbe';
import styles from './BarStack.module.css';
import { CutOff } from './CutOff';
import { cutIn, partOf } from './cut';
import { CUT_HEIGHT, leftAt, NO_HOURS_HEIGHT, PLOT, widthOf } from './geometry';
import { Lanes, lanesHeight } from './Marks';
import { Missing } from './Missing';
import type { Lane } from './markTypes';
import type { BarSeries } from './option';
import { type Key, Legend, type PaleKey, PresentLine } from './parts';
import { type Switches, useOff, type Visible, visibleIn } from './switches';

const BarChart = lazy(() => import('./BarChart'));

/** One of several charts below each other. The same object as long as nothing changes in it. */
export interface BarsOf {
  readonly keys: readonly Key[];
  /** Bars of another period, to compare with. */
  readonly pale?: PaleKey;
  readonly unit: string;
  /** In rem. */
  readonly height: number;
  /** As long as there is something to know: places that are still to come have no value. */
  readonly series: readonly BarSeries[];
  /** The scale that fits what is visible. Bars with a higher value are cut off, and have it written beside them. */
  readonly scaleOf: (visible: Visible) => Scale;
  readonly write: (value: number) => string;
}

interface Props extends Omit<BarProbeProps, 'bottom' | 'isFilling' | 'children'> {
  charts: readonly BarsOf[];
  /** Which of their keys are off. Without it, all of them are always on. */
  switches?: Switches;
  /** What was different from usual, in rows below the charts. The unit is one place. */
  lanes?: readonly Lane[];
  /** Places before which there is a line. Has to be the same object as long as nothing changes. */
  lines: readonly number[];
  /** The end of the last place that has begun, if there is more to come. `null` if not. */
  present: number | null;
}

/**
 * Bars below each other, with one position at which all of them can be read.
 *
 * As in a `Stack`, the canvases are transparent, and what marks a place in all of them lies behind them.
 */
export function BarStack({ charts, switches, lanes = [], lines, present, ...probe }: Props) {
  const { count, first, left } = probe;
  return (
    <BarProbe {...probe} bottom={NO_HOURS_HEIGHT + lanesHeight(lanes)}>
      {(selected) => [
        ...charts.map((chart, index) => (
          <Chart
            key={chart.keys.map(({ name }) => name).join()}
            {...{ chart, switches, count, first, lines, left, present, selected }}
            isFirst={index === 0}
          />
        )),
        lanes.length > 0 && (
          <Lanes key="lanes" {...{ lanes, left }} view={{ from: 0, to: count }} />
        ),
      ]}
    </BarProbe>
  );
}

interface ChartProps extends Pick<Props, 'count' | 'first' | 'lines' | 'left' | 'present'> {
  chart: BarsOf;
  switches: Switches | undefined;
  selected: number | null;
  isFirst: boolean;
}

function Chart(props: ChartProps) {
  const { chart, switches, count, first, lines, left, present, selected, isFirst } = props;
  const { keys, pale, unit, height, scaleOf, write } = chart;
  const off = useOff(chart, switches);
  // Only something new may draw it again, and not each place that is selected.
  const { series, scale } = useMemo(() => {
    const visible = visibleIn(chart, off);
    return { series: visible.series, scale: scaleOf(visible) };
  }, [chart, off, scaleOf]);
  const cuts = cutIn(series, scale);
  // The chart stays as high as it is, and its plot makes room for the values.
  const top = cuts.some(({ side }) => side === 'up') ? CUT_HEIGHT : PLOT.top;
  const bottom = cuts.some(({ side }) => side === 'down') ? CUT_HEIGHT : NO_HOURS_HEIGHT;
  const zero = `${zeroAt(scale, height, top, bottom)}rem`;
  return (
    <div>
      <Legend
        {...{ keys, unit, pale, off }}
        isOfBars
        press={switches && ((id) => switches.press(chart, id))}
      />
      <div className={styles.plot} style={{ height: `${height}rem` }}>
        {missingIn(
          // Where only the other period has nothing, the values say so.
          series.filter(({ isPale }) => !isPale),
          first,
        ).map(({ from, to, side }) => (
          <Missing
            key={`${side} ${from}`}
            {...{ from: from / count, to: to / count, left }}
            top={side === 'down' ? zero : `${top}rem`}
            bottom={side === 'up' ? `calc(100% - ${zero})` : `${bottom}rem`}
          />
        ))}
        {present !== null && (
          <PresentLine present={present / count} {...{ bottom, top, left }} isNamed={isFirst} />
        )}
        <Suspense>
          <BarChart {...{ series, scale, count, lines, left, top, bottom }} />
        </Suspense>
        {scale.min !== undefined && (
          <span
            className={styles.zero}
            style={{ left: leftAt(0, left), width: widthOf(1, left), top: zero }}
          />
        )}
        {cuts.length > 0 && (
          <CutOff
            {...{ cuts, left, top, bottom, write }}
            view={{ from: 0, to: count }}
            selected={selected === null ? null : selected + 0.5}
            hasKeys={series.some(({ side }) => side === undefined)}
          />
        )}
      </div>
    </div>
  );
}

/** Where 0 is in a chart of this height, in rem. */
function zeroAt({ min = 0, max }: Scale, height: number, top: number, bottom: number): number {
  return top + ((height - top - bottom) * max) / (max - min);
}

interface Unknown {
  readonly from: number;
  readonly to: number;
  /** Only above or below 0. */
  readonly side?: BarSeries['side'];
}

/**
 * Where nothing is known, from the first place on that could have something: all of a place, or only the part
 * of one series. Places beside each other are one. Without a mark, these would look as if there had been
 * nothing.
 */
export function missingIn(series: readonly BarSeries[], first = 0): Unknown[] {
  const isKnown = ({ values }: BarSeries, index: number) => (values[index] ?? null) !== null;
  const length = Math.max(...series.map(({ values }) => values.length));
  const all: Unknown[] = [];
  const parts: Unknown[] = [];
  const add = (missing: Unknown[], next: Unknown) => {
    const last = missing.filter(({ side }) => side === next.side).at(-1);
    if (last?.to === next.from) missing.splice(missing.indexOf(last), 1, { ...last, to: next.to });
    else missing.push(next);
  };
  for (let index = first; index < length; index++) {
    if (!series.some((one) => isKnown(one, index))) {
      add(all, { from: index, to: index + 1 });
      continue;
    }
    series.forEach((one, order) => {
      if (isKnown(one, index)) return;
      const { from, to } = partOf(series, order);
      add(parts, { from: index + from, to: index + to, ...(one.side && { side: one.side }) });
    });
  }
  return [...all, ...parts];
}
