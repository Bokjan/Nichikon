import { useLayoutEffect, useRef, useState } from 'react';
import styles from './CutOff.module.css';
import { type Cut, placed } from './cut';
import { CUT_HEIGHT, leftAt, PLOT, readRem, widthOf } from './geometry';
import { lengthOf, partOf, type Span } from './span';

/** In rem. A digit of the numbers, which are all as wide, and the colour before one of them. */
const [DIGIT, KEY] = [0.44, 0.75];
/** From the edge to the break. */
const BREAK = 0.4;
const beside = (edge: number) => `calc(${edge}rem + ${BREAK}rem)`;
/** Half of the height of that of a line. */
const HALF = 0.25;
/** Between two of them that are both of one place. */
const SPACE = 0.1;
/** As wide as the values beside the selected place can become, which lie over the numbers. */
const READOUT = 13;

interface Props {
  cuts: readonly Cut[];
  /** The visible part of the axis. */
  view: Span;
  /** Of lines, which are too thin for a gap to be seen: how much of the plot is above 0, from 0 to 1. */
  above?: number;
  /** Room for the numbers beside, above and below the charts, in rem. */
  left: number;
  top: number;
  bottom: number;
  /** Whether bars of several colours are beside each other. */
  hasKeys?: boolean;
  /** Where something is selected on the axis. Near that, there are no numbers, so that nobody reads a part of one. */
  selected: number | null;
  write: (value: number) => string;
}

/** What tells that bars or lines are cut off: a break near the edge, and beyond that, the values. */
export function CutOff(props: Props) {
  const { cuts, view, above, left, top, bottom } = props;
  return (
    <>
      {cuts.map(({ at, side, from, to }) => {
        const key = `${side} ${at}`;
        const place = {
          left: leftAt(partOf(view, from), left),
          width: widthOf((to - from) / lengthOf(view), left),
        };
        if (above === undefined) {
          const edge = side === 'up' ? { top: beside(top) } : { bottom: beside(bottom) };
          return <span key={key} className={styles.break} style={{ ...place, ...edge }} />;
        }
        // In the middle of what is above 0 if there is little of it, and never on the line at 0.
        const middle = `(100% - ${top + bottom}rem) * ${above / 2}`;
        const down = `min(${BREAK + HALF}rem, ${middle})`;
        return (
          <span
            key={key}
            className={styles.break}
            data-line
            style={{ ...place, top: `calc(${top}rem + ${down} - ${HALF}rem)` }}
          >
            {/* Slanted by as much for a line as for the few minutes of one that is enlarged. */}
            <svg viewBox="0 0 2 2" preserveAspectRatio="none" aria-hidden="true">
              <path className={styles.gap} d="M0 1 2 0V1L0 2Z" />
              <path className={styles.edges} d="M0 1 2 0M0 2 2 1" />
            </svg>
          </span>
        );
      })}
      {/* What a finger has just moved into sight has no room yet. */}
      {top >= CUT_HEIGHT && <Numbers {...props} side="up" />}
      {bottom >= CUT_HEIGHT && <Numbers {...props} side="down" />}
    </>
  );
}

function Numbers(props: Props & { side: Cut['side'] }) {
  const { side, view, left, hasKeys = false, selected, write } = props;
  const row = useRef<HTMLDivElement>(null);
  const width = useWidth(row);
  const cuts = props.cuts.filter((cut) => cut.side === side);
  const placeOf = (at: number) => left + (width - left - PLOT.right) * partOf(view, at);
  const labels = cuts.map(({ at, values }) => {
    const texts = values.map(({ color, value, isPale }) => ({ color, isPale, text: write(value) }));
    const widths = texts.map(({ text }) => text.length * DIGIT + (hasKeys ? KEY : 0) + SPACE);
    return {
      ...{ key: at, texts, at: placeOf(at) },
      width: widths.reduce((sum, width) => sum + width, 0),
      value: Math.max(...values.map(({ value }) => value)),
    };
  });
  const lefts = placed(labels, left, width);
  const isCovered = (at: number) => selected !== null && Math.abs(at - placeOf(selected)) < READOUT;
  return (
    <div ref={row} className={styles.numbers} data-side={side} aria-hidden="true">
      {labels.map(({ key, texts, at, width }, order) => {
        const place = lefts[order] ?? null;
        if (place === null) return null;
        return (
          <span
            key={key}
            className={styles.number}
            data-covered={isCovered(at) || undefined}
            style={{ left: `${place}rem`, width: `${width}rem` }}
          >
            {texts.map(({ color, text, isPale }) => (
              <span key={`${color} ${isPale}`} className={isPale ? styles.pale : undefined}>
                {hasKeys && <i className={styles.key} style={{ background: `var(${color})` }} />}
                {text}
              </span>
            ))}
          </span>
        );
      })}
    </div>
  );
}

/** Of a phone, until it is known. */
const USUAL_WIDTH = 20;

/** How wide something is in rem, which also changes with the size of the text. */
function useWidth(element: React.RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(USUAL_WIDTH);
  useLayoutEffect(() => {
    const { current } = element;
    if (!current) return;
    const read = () => setWidth(current.clientWidth / readRem() || USUAL_WIDTH);
    read();
    const observer = new ResizeObserver(read);
    observer.observe(current);
    return () => observer.disconnect();
  }, [element]);
  return width;
}
