import {
  type CSSProperties,
  type FocusEvent,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  useState,
} from 'react';
import { leftAt, PLOT, readRem, widthOf } from './geometry';
import styles from './Probe.module.css';

interface Props {
  /** What can be selected here, for screen readers. */
  label: string;
  /** Minutes on the time axis. */
  length: number;
  stepMinutes: number;
  /** The first and the last step that can be selected. */
  first: number;
  last: number;
  /** Whether a step stands for all of its time, as an average does, and not only for its start. */
  isSpan?: boolean;
  /** Room below the last chart, in rem, where the line does not go. */
  bottom: number;
  /** What is at a step, in words. */
  describe: (index: number) => string;
  /** The same to look at, beside the line. */
  readout: (index: number) => ReactNode;
  /** The charts, with the selected step if there is one. */
  children: (index: number | null) => ReactNode;
}

const DAY_MINUTES = 24 * 60;

/** How far a key goes, in minutes. */
function keyMinutes(key: string, length: number): number | null {
  // On an axis of several days, one would never arrive with such small steps.
  const [step, page] = length > 2 * DAY_MINUTES ? [60, DAY_MINUTES] : [10, 60];
  switch (key) {
    case 'ArrowLeft':
    case 'ArrowDown':
      return -step;
    case 'ArrowRight':
    case 'ArrowUp':
      return step;
    case 'PageDown':
      return -page;
    case 'PageUp':
      return page;
    default:
      return null;
  }
}

/**
 * Lets the user pick a moment in one or several charts with the same time axis, and shows the values
 * at that moment: with the mouse, with a finger that slides along, or with the arrow keys.
 *
 * ECharts has something like it, but only for a single chart and not for the keyboard, and on a
 * phone it stays when the finger begins to scroll the page. Its tooltips also need `style`
 * attributes, which the Content-Security-Policy does not allow.
 */
export function Probe(props: Props) {
  const { label, length, stepMinutes, isSpan, first, last } = props;
  const { bottom, describe, readout, children } = props;
  const [index, setIndex] = useState<number | null>(null);
  const clamp = (index: number) => Math.min(Math.max(index, first), last);
  const selected = index === null ? null : clamp(index);
  // What a screen reader says stays the same as long as the user does nothing. Otherwise, it would
  // read out the last values again and again, since new ones come every minute.
  const [spoken, setSpoken] = useState<number | null>(null);
  const said = clamp(spoken ?? last);
  const select = (index: number) => {
    setIndex(index);
    setSpoken(index);
  };

  const follow = (event: PointerEvent<HTMLElement>) => {
    const { left, width } = event.currentTarget.getBoundingClientRect();
    const rem = readRem();
    const part =
      (event.clientX - left - PLOT.left * rem) / (width - (PLOT.left + PLOT.right) * rem);
    const step = (part * length) / stepMinutes;
    select(isSpan ? Math.floor(step) : Math.round(step));
  };
  const leave = (event: PointerEvent | KeyboardEvent | FocusEvent) => {
    setIndex(null);
    if (event.currentTarget !== document.activeElement) setSpoken(null);
  };

  const press = (event: KeyboardEvent) => {
    const minutes = keyMinutes(event.key, length);
    const next =
      event.key === 'Home'
        ? first
        : event.key === 'End'
          ? last
          : minutes === null
            ? null
            : // At least one step, however long that is.
              said + Math.sign(minutes) * Math.max(Math.abs(minutes) / stepMinutes, 1);
    if (event.key === 'Escape') leave(event);
    if (next === null) return;
    // The page would scroll as well.
    event.preventDefault();
    select(clamp(Math.round(next)));
  };

  const width = isSpan ? stepMinutes / length : 0;
  const start = selected === null ? 0 : (selected * stepMinutes) / length;
  const part = start + width / 2;
  return (
    <div className={styles.probe}>
      {children(selected)}
      <div
        className={styles.surface}
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-valuemin={first}
        aria-valuemax={last}
        aria-valuenow={said}
        aria-valuetext={describe(said)}
        onPointerDown={follow}
        onPointerMove={follow}
        onPointerLeave={leave}
        // The browser has taken over, to scroll the page.
        onPointerCancel={leave}
        onKeyDown={press}
        onFocus={() => setSpoken(said)}
        onBlur={leave}
      />
      {selected !== null && (
        <div
          className={styles.overlay}
          style={{ '--at': leftAt(part) } as CSSProperties}
          data-side={part > 0.5 ? 'left' : 'right'}
          aria-hidden="true"
        >
          <div
            className={styles.cursor}
            style={{ left: leftAt(start), width: widthOf(width), bottom: `${bottom}rem` }}
          />
          <div className={styles.readout}>{readout(selected)}</div>
        </div>
      )}
    </div>
  );
}
