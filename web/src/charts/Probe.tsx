import { type CSSProperties, type KeyboardEvent, type ReactNode, useId, useState } from 'react';
import { leftAt, visiblePart, widthOf } from './geometry';
import styles from './Probe.module.css';
import { lengthOf, partOf, type Span, shortestSpan, spanAround, unlessWhole } from './span';
import { useGestures } from './useGestures';
import type { Zoom } from './useZoom';

interface Props {
  /** What can be selected here, for screen readers. */
  label: string;
  /** Minutes on the whole time axis. All other times here are minutes since its start. */
  length: number;
  /** The visible part of it. */
  view: Span;
  zoom: Zoom;
  stepMinutes: number;
  /** When the first step begins, if that is not at the start of the axis. */
  offset?: number;
  /** When the first and the last step begin that can be selected. */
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
  /** A part of the axis in words. */
  spanText: (span: Span) => string;
  /** The charts, with the selected step if there is one. */
  children: (index: number | null) => ReactNode;
}

const HOUR_MINUTES = 60;
const DAY_MINUTES = 24 * HOUR_MINUTES;

/** How far a key goes, in minutes. */
function keyMinutes(key: string, visible: number): number | null {
  // On an axis of several days, one would never arrive with such small steps, and in a part of an hour,
  // one would be out of it at once.
  const [step, page] =
    visible > 2 * DAY_MINUTES
      ? [HOUR_MINUTES, DAY_MINUTES]
      : visible > 4 * HOUR_MINUTES
        ? [10, HOUR_MINUTES]
        : [1, 10];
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

const clamp = (value: number, least: number, most: number) =>
  Math.min(Math.max(value, least), most);

/**
 * Lets the user pick a moment in one or several charts with the same time axis, and shows the values
 * at that moment: with the mouse, with a finger that slides along, or with the arrow keys. Also where
 * the user chooses which part of the axis to see (see `useGestures`, and the keys below).
 *
 * ECharts has something like it, but only for a single chart and not for the keyboard, and on a
 * phone it stays when the finger begins to scroll the page. Its tooltips also need `style`
 * attributes, which the Content-Security-Policy does not allow.
 */
export function Probe(props: Props) {
  const { label, length, view, zoom, stepMinutes, offset = 0, first, last, isSpan } = props;
  const { bottom, describe, readout, spanText, children } = props;
  const surface = zoom.charts;
  const help = useId();

  // In minutes, so that it stays the same when the steps become longer or shorter.
  const [minute, setMinute] = useState<number | null>(null);
  // What a screen reader says stays the same as long as the user does nothing. Otherwise, it would
  // read out the last values again and again, since new ones come every minute.
  const [spoken, setSpoken] = useState<number | null>(null);

  const stepAt = (minute: number) => {
    const step = (minute - offset) / stepMinutes;
    return isSpan ? Math.floor(step) : Math.round(step);
  };
  const startOf = (index: number) => offset + index * stepMinutes;
  // The steps that begin before the end of what is visible, and those of them with values, which may be
  // none. One that begins just at the end is the first one of what comes next.
  const seen = {
    first: (isSpan ? Math.floor : Math.ceil)((view.from - offset) / stepMinutes),
    last: Math.ceil((view.to - offset) / stepMinutes) - 1,
  };
  const low = Math.max(stepAt(first), seen.first);
  const high = Math.min(stepAt(last), seen.last);
  const isEmpty = low > high;
  const selected = minute === null || isEmpty ? null : clamp(stepAt(minute), low, high);
  const said = isEmpty
    ? clamp(stepAt(spoken ?? last), seen.first, seen.last)
    : clamp(stepAt(spoken ?? last), low, high);

  const select = (minute: number) => {
    setMinute(minute);
    setSpoken(minute);
  };
  const leave = () => {
    setMinute(null);
    if (surface.current !== document.activeElement) setSpoken(null);
  };
  const { selection, isTooShort, handlers } = useGestures({
    ...{ surface, length, stepMinutes, view, zoom, leave },
    read: select,
  });

  const visible = lengthOf(view);
  /** Shows a part of this length with the minute at `part` of it. */
  const show = (minute: number, part: number, minutes: number) => {
    const shortest = Math.min(shortestSpan(stepMinutes), visible);
    const span = spanAround(minute, part, minutes, { axis: length, shortest });
    zoom.settle(unlessWhole(span, length));
  };
  /** Moves the visible part along if a step is outside of it. */
  const reveal = (start: number) => {
    const width = isSpan ? stepMinutes : 0;
    const margin = Math.max(0.1, width / visible);
    if (start < view.from) show(start, 0.1, visible);
    else if (start >= view.to || start + width > view.to) show(start, 1 - margin, visible);
  };
  const press = (event: KeyboardEvent) => {
    // Those are for the browser: to zoom the page, or to go back.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const start = startOf(said);
    const minutes = keyMinutes(event.key, visible);
    if (event.key === 'Escape') leave();
    else if (event.key === '+' || event.key === '-') {
      select(start);
      show(start, partOf(view, start), event.key === '+' ? visible / 2 : visible * 2);
    } else if (event.key === '0') {
      zoom.settle(null);
    } else if (event.key === 'Home' || event.key === 'End' || minutes !== null) {
      const next =
        minutes === null
          ? event.key === 'Home'
            ? first
            : last
          : // At least one step, however long that is.
            start + Math.sign(minutes) * Math.max(Math.abs(minutes), stepMinutes);
      const target = startOf(stepAt(clamp(next, first, last)));
      select(target);
      reveal(target);
    } else return;
    // The page would scroll as well.
    if (event.key !== 'Escape') event.preventDefault();
  };

  const start = selected === null ? 0 : partOf(view, startOf(selected));
  const end = selected === null || !isSpan ? start : partOf(view, startOf(selected + 1));
  return (
    <div className={styles.probe}>
      {children(selected)}
      <div
        ref={surface}
        className={styles.surface}
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-describedby={help}
        // Where nothing has been measured yet, the position is after the last value.
        aria-valuemin={Math.min(first, startOf(said))}
        aria-valuemax={Math.max(last, startOf(said))}
        aria-valuenow={startOf(said)}
        aria-valuetext={describe(said)}
        {...handlers}
        onKeyDown={press}
        onFocus={() => setSpoken(startOf(said))}
        onBlur={leave}
      />
      <p id={help} hidden>
        矢印キーで時刻を選びます。「+」で拡大、「-」で縮小、「0」で全体を表示します。
      </p>
      {selection !== null ? (
        <Overlay
          {...{ bottom }}
          start={partOf(view, selection.from)}
          end={partOf(view, selection.to)}
          kind={isTooShort ? 'short' : 'selection'}
        >
          {!isTooShort && spanText(selection)}
        </Overlay>
      ) : (
        selected !== null && <Overlay {...{ start, end, bottom }}>{readout(selected)}</Overlay>
      )}
    </div>
  );
}

interface OverlayProps {
  /** Which part of the plots is marked, from 0 to 1. A line if both are the same. */
  start: number;
  end: number;
  bottom: number;
  kind?: 'selection' | 'short';
  /** What is written beside it. */
  children: ReactNode;
}

function Overlay({ start, end, bottom, kind, children }: OverlayProps) {
  // An average can have begun before what is visible.
  const { from, width } = visiblePart(start, end);
  const middle = from + width / 2;
  return (
    <div
      className={styles.overlay}
      style={{ '--at': leftAt(middle) } as CSSProperties}
      data-side={middle > 0.5 ? 'left' : 'right'}
      aria-hidden="true"
    >
      <div
        className={styles.cursor}
        style={{ left: leftAt(from), width: widthOf(width), bottom: `${bottom}rem` }}
        data-kind={kind}
      />
      {children && <div className={styles.readout}>{children}</div>}
    </div>
  );
}
