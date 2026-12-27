import type { CSSProperties } from 'react';
import type { Scale } from './axis';
import { missingIn } from './BarStack';
import { CutOff } from './CutOff';
import { cutIn, limitOf } from './cut';
import { CUT_HEIGHT, leftAt, NO_HOURS_HEIGHT, PLOT, topAt, widthOf } from './geometry';
import { Missing } from './Missing';
import type { BarSeries } from './option';
import styles from './PlainBars.module.css';

interface LinesProps {
  scale: Scale;
  /** Room above and below the plot, in rem. */
  top: number;
  bottom: number;
}

/** The lines of an axis from 0 up, and their numbers beside them. */
export function PlainLines({ scale, top, bottom }: LinesProps) {
  const values = Array.from(
    { length: Math.round(scale.max / scale.interval) + 1 },
    (_, index) => index * scale.interval,
  );
  return values.map((value) => (
    <span
      key={value}
      className={styles.line}
      style={{ top: topAt(1 - value / scale.max, top, bottom), left: leftAt(0) }}
      data-zero={value === 0 || undefined}
      aria-hidden="true"
    >
      <span className={styles.number}>{value}</span>
    </span>
  ));
}

interface Props {
  /** Those of one place are beside each other. */
  series: readonly BarSeries[];
  scale: Scale;
  /** The first place that could have something. */
  first: number;
  /** In rem, at the least. */
  height: number;
  /** What is selected of them, if they are to be read one by one. */
  selected?: number | null;
  /** Which of them is not of now, although it looks like that. */
  pale?: number | null;
  write: (value: number) => string;
}

/** A few bars without a canvas. They follow the size of the text, the width and, on paper, its colours. */
export function PlainBars(props: Props) {
  const { series, scale, first, height, selected = null, pale = null, write } = props;
  const count = Math.max(...series.map(({ values }) => values.length));
  const cuts = cutIn(series, scale);
  const [top, bottom] = [cuts.length > 0 ? CUT_HEIGHT : PLOT.top, NO_HOURS_HEIGHT];
  const inPlot = { top: `${top}rem`, bottom: `${bottom}rem` };
  return (
    <div className={styles.plot} style={{ minHeight: `${height}rem` }}>
      <PlainLines {...{ scale, top, bottom }} />
      {missingIn(series, first).map(({ from, to }) => (
        <Missing
          key={from}
          {...{ from: from / count, to: to / count, left: PLOT.left, ...inPlot }}
        />
      ))}
      {Array.from({ length: count }, (_, index) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: that is what they are
          key={index}
          className={styles.place}
          data-pale={index === pale || undefined}
          style={{ left: leftAt(index / count), width: widthOf(1 / count), ...inPlot }}
        >
          {series.map((one) => {
            const value = one.values[index] ?? 0;
            const limit = limitOf(one, scale);
            return (
              <span
                key={one.color}
                className={styles.bar}
                data-cut={value > limit || undefined}
                style={
                  {
                    height: `${(Math.min(value, limit) / limit) * 100}%`,
                    '--color': `var(${one.color})`,
                  } as CSSProperties
                }
              />
            );
          })}
        </div>
      ))}
      {cuts.length > 0 && (
        <CutOff
          {...{ cuts, top, bottom, write }}
          view={{ from: 0, to: count }}
          selected={selected === null ? null : selected + 0.5}
          left={PLOT.left}
          hasKeys={series.length > 1}
        />
      )}
    </div>
  );
}
