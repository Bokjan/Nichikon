import { useLayoutEffect, useRef, useState } from 'react';
import styles from './CutBars.module.css';
import { type Cut, placed } from './cut';
import { leftAt, PLOT, readRem, widthOf } from './geometry';

/** In rem. A digit of the numbers, which are all as wide, and the colour before one of them. */
const [DIGIT, KEY] = [0.44, 0.75];
/** Between two of them that are both of one place. */
const SPACE = 0.1;
/** As wide as the values beside the selected place can become, which lie over the numbers. */
const READOUT = 13;

interface Props {
  cuts: readonly Cut[];
  count: number;
  /** Room for the numbers beside, above and below the charts, in rem. */
  left: number;
  top: number;
  bottom: number;
  /** Whether bars of several colours are beside each other. */
  hasKeys: boolean;
  /** What is selected. Near that, there are no numbers, so that nobody reads a part of one. */
  selected: number | null;
  write: (value: number) => string;
}

/** What tells that bars are cut off: a break near the edge, and beyond that, the values. */
export function CutBars(props: Props) {
  const { cuts, count, left, top, bottom } = props;
  return (
    <>
      {cuts.map(({ index, side, from, to }) => (
        <span
          key={`${side} ${index}`}
          className={styles.break}
          data-side={side}
          style={{
            left: leftAt(from / count, left),
            width: widthOf((to - from) / count, left),
            [side === 'up' ? 'top' : 'bottom']: `calc(${side === 'up' ? top : bottom}rem + 0.4rem)`,
          }}
        />
      ))}
      <Numbers {...props} side="up" />
      <Numbers {...props} side="down" />
    </>
  );
}

function Numbers(props: Props & { side: Cut['side'] }) {
  const { side, count, left, hasKeys, selected, write } = props;
  const row = useRef<HTMLDivElement>(null);
  const width = useWidth(row);
  const cuts = props.cuts.filter((cut) => cut.side === side);
  const middleOf = (index: number) => left + ((width - left - PLOT.right) * (index + 0.5)) / count;
  const labels = cuts.map(({ index, values }) => {
    const texts = values.map(({ color, value, isPale }) => ({ color, isPale, text: write(value) }));
    const widths = texts.map(({ text }) => text.length * DIGIT + (hasKeys ? KEY : 0) + SPACE);
    return {
      ...{ index, texts, at: middleOf(index) },
      width: widths.reduce((sum, width) => sum + width, 0),
      value: Math.max(...values.map(({ value }) => value)),
    };
  });
  const lefts = placed(labels, left, width);
  const isCovered = (at: number) =>
    selected !== null && Math.abs(at - middleOf(selected)) < READOUT;
  return (
    <div ref={row} className={styles.numbers} data-side={side} aria-hidden="true">
      {labels.map(({ index, texts, at, width }, order) => {
        const place = lefts[order] ?? null;
        if (place === null) return null;
        return (
          <span
            key={index}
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
