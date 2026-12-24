import { type KeyboardEvent, lazy, type ReactNode, Suspense, useRef } from 'react';
import type { Scale } from './axis';
import styles from './BarStack.module.css';
import { leftAt, NO_HOURS_HEIGHT, PLOT, widthOf } from './geometry';
import type { BarSeries } from './option';
import { type Key, Legend, PresentLine } from './parts';
import { Overlay, Surface } from './Surface';
import { usePosition } from './usePosition';
import { useReading } from './useReading';

const BarChart = lazy(() => import('./BarChart'));

/** One of several charts below each other. The same object as long as nothing changes in it. */
export interface BarsOf {
  readonly keys: readonly Key[];
  readonly unit: string;
  /** In rem. */
  readonly height: number;
  /** As long as there is something to know: places that are still to come have no value. */
  readonly series: readonly BarSeries[];
  readonly scale: Scale;
}

interface Props {
  charts: readonly BarsOf[];
  /** How many places there are on the axis, which is the same for all charts. */
  count: number;
  /** The last one that has begun. */
  last: number;
  /** Places before which there is a line. Has to be the same object as long as nothing changes. */
  lines: readonly number[];
  /** Room for the numbers beside the charts, in rem. */
  left: number;
  /** The end of the last place that has begun, if there is more to come. `null` if not. */
  present: number | null;
  /** What can be selected, and which keys do that, for screen readers. */
  label: string;
  help: string;
  /** How many places a large step has. */
  page: number;
  /** What is at a place, in words. */
  describe: (index: number) => string;
  /** The same to look at. `isHeld` says that it stays there, and can have something to press. */
  readout: (index: number, isHeld: boolean) => ReactNode;
  /** Goes to what is behind a place. */
  open: (index: number) => void;
}

/**
 * Bars below each other, with one position at which all of them can be read. An axis has one place for each
 * bar, and there is no zoom: what is behind a bar shows more of it.
 *
 * As in a `Stack`, the canvases are transparent, and what marks a place in all of them lies behind them.
 */
export function BarStack(props: Props) {
  const { charts, count, last, lines, left, present, label, help, page } = props;
  const { describe, readout, open } = props;
  const surface = useRef<HTMLDivElement>(null);
  const view = { from: 0, to: count };
  const position = usePosition({ surface, view, step: 1, first: 0, last, isSpan: true });
  const { selected, said, nearest, select } = position;
  const { isHeld, drop, handlers } = useReading({ surface, position, count, left, open });

  const press = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const next = {
      ArrowLeft: said - 1,
      ArrowDown: said - 1,
      ArrowRight: said + 1,
      ArrowUp: said + 1,
      PageDown: said - page,
      PageUp: said + page,
      Home: 0,
      End: last,
    }[event.key];
    if (event.key === 'Escape') drop();
    else if (event.key === 'Enter') open(said);
    else if (next !== undefined) select(nearest(next));
    else return;
    // The page would scroll as well.
    if (event.key !== 'Escape') event.preventDefault();
  };

  const overlay = selected !== null && (
    <Overlay
      start={selected / count}
      end={(selected + 1) / count}
      bottom={NO_HOURS_HEIGHT}
      left={left}
    >
      {readout(selected, isHeld)}
    </Overlay>
  );
  return (
    <Surface
      {...{ surface, label, help, overlay }}
      range={{ min: 0, max: last, now: said }}
      text={describe(said)}
      handlers={{ ...handlers, onKeyDown: press, onFocus: position.hold }}
      opens
    >
      {charts.map(({ keys, unit, height, series, scale }, index) => (
        <div key={keys.map(({ name }) => name).join()}>
          <Legend {...{ keys, unit }} isOfBars />
          <div className={styles.plot} style={{ height: `${height}rem` }}>
            {missingIn(series).map(({ from, to }) => (
              <span
                key={from}
                className={styles.missing}
                style={{
                  left: leftAt(from / count, left),
                  width: widthOf((to - from) / count, left),
                  top: `${PLOT.top}rem`,
                  bottom: `${NO_HOURS_HEIGHT}rem`,
                }}
              />
            ))}
            {present !== null && (
              <PresentLine
                present={present / count}
                bottom={NO_HOURS_HEIGHT}
                left={left}
                isNamed={index === 0}
              />
            )}
            <Suspense>
              <BarChart {...{ series, scale, count, lines, left }} />
            </Suspense>
            {scale.min !== undefined && (
              <span
                className={styles.zero}
                style={{
                  left: leftAt(0, left),
                  width: widthOf(1, left),
                  top: `${zeroAt(scale, height)}rem`,
                }}
              />
            )}
          </div>
        </div>
      ))}
    </Surface>
  );
}

/** Where 0 is in a chart of this height, in rem. */
function zeroAt({ min = 0, max }: Scale, height: number): number {
  return PLOT.top + ((height - PLOT.top - NO_HOURS_HEIGHT) * max) / (max - min);
}

/**
 * The places at which none of the series has a value, those beside each other as one. Without a mark,
 * these would look as if there had been nothing.
 */
export function missingIn(series: readonly BarSeries[]): { from: number; to: number }[] {
  const missing: { from: number; to: number }[] = [];
  const length = Math.max(...series.map(({ values }) => values.length));
  for (let index = 0; index < length; index++) {
    if (series.some(({ values }) => (values[index] ?? null) !== null)) continue;
    const before = missing.at(-1);
    if (before?.to === index) before.to++;
    else missing.push({ from: index, to: index + 1 });
  }
  return missing;
}
