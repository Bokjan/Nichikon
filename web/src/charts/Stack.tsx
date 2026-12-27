import { lazy, Suspense, useMemo, useState } from 'react';
import { isFlowing } from '../format';
import type { Scale, Tick } from './axis';
import { CutOff } from './CutOff';
import { type Cut, cutLines } from './cut';
import { CUT_HEIGHT, HOURS_HEIGHT, leftAt, NO_HOURS_HEIGHT, PLOT, topAt } from './geometry';
import { Lanes, lanesHeight, Marks } from './Marks';
import type { Lane, Mark } from './markTypes';
import { colorAt, PLACE } from './meaning';
import type { Series } from './option';
import { Probe } from './Probe';
import {
  inWords,
  isWithin,
  type Key,
  Legend,
  type PaleKey,
  PresentLine,
  type Reading,
  Readout,
  Remarks,
  type Room,
  type Row,
  roomFor,
} from './parts';
import styles from './Stack.module.css';
import { lengthOf, partOf, type Span } from './span';
import { type Switches, useOff, type Visible, visibleIn } from './switches';
import type { Zoom } from './useZoom';

const LineChart = lazy(() => import('./LineChart'));

/** One of several charts below each other. The same object as long as nothing changes in it. */
export interface Chart {
  readonly keys: readonly Key[];
  /** Lines of another period, to compare with. */
  readonly pale?: PaleKey;
  readonly unit: string;
  /** In rem, with the hours below it if it is the last one. In a stack that fills something, the least. */
  readonly height: number;
  readonly series: readonly Series[];
  /**
   * The scale that fits what is visible of the steps from the first one up to the second one, which is not one.
   * Without the spikes in it, unless `isClose` says that so little is visible that one wants to see them.
   */
  readonly scaleOf: (from: number, to: number, visible: Visible, isClose: boolean) => Scale;
  /** For the value of a spike that is cut off. */
  readonly write?: (value: number) => string;
}

interface Props {
  charts: readonly Chart[];
  /** Which of their keys are off. Without it, all of them are always on. */
  switches?: Switches;
  /** Minutes on the time axis, which is the same for all of them. */
  length: number;
  zoom: Zoom;
  stepMinutes: number;
  /** When the first step begins, in minutes since the start of the axis, if that is another one. */
  offset?: number;
  /** Those of the visible part. Has to be the same object as long as nothing changes. */
  ticks: readonly Tick[];
  hasTickLines?: boolean;
  /** When the first and the last step with a value begin, in minutes since the start of the axis. */
  first: number;
  last: number;
  /** The last one of the period itself, if there is something to compare with after it. */
  usual?: number;
  /** When a step was, and what was measured. */
  timeOf: (index: number) => string;
  rowsAt: (index: number) => readonly Row[];
  /** When the values of another period were that are beside those of a step, if there are any. */
  otherTimeOf?: (index: number) => string | undefined;
  /** How one speaks of that period. */
  otherName?: string | undefined;
  /** What was different from usual at a step. `isShown` says that it is to look at, and can be shorter. */
  remarksAt?: (index: number, isShown?: boolean) => readonly string[];
  /** The same to look at, behind the lines and below them. In minutes since the start of the axis. */
  marks?: readonly Mark[];
  lanes?: readonly Lane[];
  /** A part of the axis in words. */
  spanText: (span: Span) => string;
  /** The longest that this can say. */
  longestSpan: string;
  /** The present time, in minutes since the start of the axis. It may be outside of it. */
  present: number;
  /** Whether the charts share all of the height of what they are in, a column of a flexbox. */
  isFilling?: boolean;
}

/**
 * Charts with the same time axis below each other, and one position at which the values of all of them
 * can be read. Two quantities with different units never share a chart.
 *
 * The user can zoom into all of them at once. The scales then fit what is visible, but only when it
 * rests: while a finger moves the charts, the lines would go up and down as well.
 *
 * The canvases are transparent. What marks a time in all of them can lie behind them, placed with
 * `partOf`, `leftAt` and `widthOf` like the line at the present time.
 */
export function Stack(props: Props) {
  const { charts, length, zoom, stepMinutes, offset = 0, ticks, hasTickLines = false } = props;
  const { first, last, usual = last, timeOf, rowsAt, spanText, longestSpan } = props;
  const { present, otherName, switches, isFilling } = props;
  const { otherTimeOf = () => undefined, remarksAt = () => [], marks = [], lanes = [] } = props;
  const isSpan = charts.some(({ series }) => series.some(({ meaning }) => meaning === 'average'));
  const whole = useMemo(() => ({ from: 0, to: length }), [length]);
  const view = zoom.span ?? whole;
  const settled = zoom.settled ?? whole;
  const describe = (index: number) => {
    const values = rowsAt(index).map((row) => inWords(row, otherName));
    return [timeOf(index), ...values, ...remarksAt(index), otherTimeOf(index)]
      .filter(Boolean)
      .join('、');
  };
  const readingAt = (index: number): Reading => ({
    time: timeOf(index),
    rows: rowsAt(index),
    otherTime: otherTimeOf(index),
  });
  // Only when somebody looks at the values, since there can be many of them.
  let room: Room | null = null;
  const findRoom = () => {
    const [from = 0, to = 0] = [first, last].map((at) => Math.round((at - offset) / stepMinutes));
    const steps = Array.from({ length: to - from + 1 }, (_, at) => from + at);
    // Times take long to write, and some of them have all the lengths that there are.
    const every = Math.ceil(steps.length / MOST_TIMES);
    return roomFor(
      steps.map((step, at) =>
        at % every === 0 ? readingAt(step) : { time: '', rows: rowsAt(step) },
      ),
    );
  };
  return (
    <Probe
      label="時刻ごとの値"
      {...{
        length,
        view,
        zoom,
        stepMinutes,
        offset,
        isSpan,
        first,
        last,
        usual,
        describe,
        spanText,
        longestSpan,
        isFilling,
      }}
      bottom={HOURS_HEIGHT + lanesHeight(lanes)}
      readout={(index) => {
        room ??= findRoom();
        return (
          <>
            <Readout {...readingAt(index)} room={room} />
            <Remarks texts={remarksAt(index, true)} />
          </>
        );
      }}
    >
      {(index) => [
        ...charts.map((chart, position) => (
          <One
            key={chart.keys.map(({ name }) => name).join()}
            {...{
              chart,
              switches,
              settled,
              view,
              offset,
              stepMinutes,
              isSpan,
              ticks,
              hasTickLines,
              isFilling,
            }}
            {...{ index, marks }}
            isMoving={zoom.isMoving}
            hasHours={position === charts.length - 1}
            isNamed={position === 0}
            present={partOf(view, present)}
          />
        )),
        lanes.length > 0 && <Lanes key="lanes" {...{ lanes, view }} />,
      ]}
    </Probe>
  );
}

/** Up to so many minutes, spikes are shown as high as they are. */
const CLOSE = 60;

/** An hour has 60 minutes, so with this, those of a day are not always the same ones of an hour. */
const MOST_TIMES = 200;

/** The value, or the one from before for as long as that is held. */
function useHeld<T>(value: T, isHeld: boolean): T {
  const [held, setHeld] = useState(value);
  if (isHeld) return held;
  if (held !== value) setHeld(value);
  return value;
}

interface OneProps {
  chart: Chart;
  switches: Switches | undefined;
  /** What is visible, and what was before a movement that is still going on. */
  view: Span;
  settled: Span;
  isMoving: boolean;
  offset: number;
  stepMinutes: number;
  isSpan: boolean;
  ticks: readonly Tick[];
  hasTickLines: boolean;
  hasHours: boolean;
  isNamed: boolean;
  index: number | null;
  marks: readonly Mark[];
  present: number;
  isFilling: boolean | undefined;
}

/** One of the charts, with its legend. What somebody switches off there concerns no other one. */
function One(props: OneProps) {
  const { chart, switches, view, settled, isMoving, offset, stepMinutes, isSpan } = props;
  const { ticks, hasTickLines, hasHours, isNamed, index, marks, present, isFilling } = props;
  const { keys, pale, unit, height, write = String } = chart;
  const off = useOff(chart, switches);
  const visible = useMemo(() => visibleIn(chart, off), [chart, off]);
  const { series, side } = visible;
  /** What is cut off of it in a part of the axis. With only what is below 0, nothing above that is missing. */
  const cutsIn = (view: Span, scale: Scale) =>
    side === 'down' ? [] : cutLines({ series, scale, view, offset, stepMinutes });
  // biome-ignore lint/correctness/useExhaustiveDependencies: `cutsIn` follows from the others
  const fitting = useMemo(() => {
    const [from = 0, to = 0] = [settled.from, settled.to].map((at) => (at - offset) / stepMinutes);
    // A line also goes on to the next reading, which is outside. An average ends with its step.
    const end = Math.ceil(to) + (isSpan ? 0 : 1);
    // A finger does not end at whole minutes.
    const isClose = Math.round(lengthOf(settled)) <= CLOSE;
    const scale = chart.scaleOf(Math.max(Math.floor(from), 0), end, visible, isClose);
    // The chart stays as high as it is, and its plot makes room for the values.
    return { scale, top: cutsIn(settled, scale).length > 0 ? CUT_HEIGHT : PLOT.top };
  }, [chart, visible, settled, offset, stepMinutes, isSpan]);
  const { scale, top } = useHeld(fitting, isMoving);
  const cuts = cutsIn(view, scale);
  const at = (part: number) =>
    index === null ? null : partOf(view, offset + (index + part) * stepMinutes);
  const minute = index === null ? null : offset + index * stepMinutes;
  return (
    <div
      className={isFilling ? styles.filling : undefined}
      // The higher ones get more of what is left.
      style={isFilling ? { flexGrow: height } : undefined}
    >
      <Legend
        {...{ keys, unit, pale, off }}
        press={switches && ((id) => switches.press(chart, id))}
      />
      <Plot
        {...{ series, side, height, scale, index, hasHours, isNamed, at, minute, marks, view }}
        {...{ present, isFilling, top, cuts, write }}
      >
        <LineChart
          {...{ series, scale, stepMinutes, offset, view, ticks, hasTickLines, hasHours, top }}
        />
      </Plot>
    </div>
  );
}

interface PlotProps {
  /** Those that are visible, and the only direction that is, if there is another one. */
  series: readonly Series[];
  side: Visible['side'];
  /** In rem. */
  height: number;
  scale: Scale;
  hasHours: boolean;
  /** Whether the line at the present time has its name. */
  isNamed: boolean;
  index: number | null;
  /** Where a part of the selected step is in the plot, from 0 to 1. */
  at: (part: number) => number | null;
  /** When it begins. */
  minute: number | null;
  marks: readonly Mark[];
  view: Span;
  present: number;
  isFilling: boolean | undefined;
  /** Room above it, in rem. */
  top: number;
  cuts: readonly Cut[];
  write: (value: number) => string;
  children: React.ReactNode;
}

/**
 * A chart, with a dot on each of its lines at the selected step, and a line at the present time. A
 * curve that does not reach that has stopped.
 */
function Plot(props: PlotProps) {
  const { series, side, height, scale, hasHours, isNamed, index, at, minute, marks } = props;
  const { view, present, isFilling, top, cuts, write } = props;
  const bottom = hasHours ? HOURS_HEIGHT : NO_HOURS_HEIGHT;
  const min = scale.min ?? 0;
  return (
    <div className={styles.plot} style={{ [isFilling ? 'minHeight' : 'height']: `${height}rem` }}>
      <Marks {...{ marks, view, top, bottom }} isFirst={isNamed} />
      <div className={styles.picture}>
        <Suspense>{props.children}</Suspense>
      </div>
      <PresentLine {...{ present, top, bottom, isNamed }} />
      {cuts.length > 0 && (
        <CutOff
          {...{ cuts, view, top, bottom, write }}
          above={scale.max / (scale.max - min)}
          left={PLOT.left}
          selected={minute}
        />
      )}
      {index !== null &&
        series.map((one) => {
          const { color, values, meaning = 'moment', isPale, stepMinutes } = one;
          // Those of another period have steps of their own.
          const own = stepMinutes === undefined ? index : Math.floor((minute ?? 0) / stepMinutes);
          const value = values[own] ?? null;
          const part =
            stepMinutes === undefined
              ? at(PLACE[meaning])
              : partOf(view, (own + PLACE[meaning]) * stepMinutes);
          // That of an average can be before or after what is visible, although some of its line is not.
          if (value === null || part === null || !isWithin(part)) return null;
          // Of the line on the side that is off, nothing is to be seen either.
          if (side !== null && isFlowing(value * 1000) && value > 0 !== (side === 'up'))
            return null;
          // At the edge where the line is cut off, or has been moved beyond the scale.
          const level = Math.min(Math.max((value - min) / (scale.max - min), 0), 1);
          return (
            <span
              key={`${color} ${isPale}`}
              className={styles.dot}
              data-pale={isPale}
              style={{
                left: leftAt(part),
                top: topAt(1 - level, top, bottom),
                background: `var(${colorAt(one, value)})`,
              }}
            />
          );
        })}
    </div>
  );
}
