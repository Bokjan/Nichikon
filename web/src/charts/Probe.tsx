import type { KeyboardEvent, ReactNode } from 'react';
import { RoomFor } from './parts';
import { Cursor, Overlay, Surface } from './Surface';
import { lengthOf, partOf, type Span, shortestSpan, spanAround, unlessWhole } from './span';
import { useGestures } from './useGestures';
import { usePosition } from './usePosition';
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
  /** The one that is said before anything is selected, if that is not the last one. */
  usual?: number;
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
  /** The longest that this can say. */
  longestSpan: string;
  /** Whether the charts take all of the height that there is. */
  isFilling?: boolean | undefined;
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

/**
 * Lets the user pick a moment in one or several charts with the same time axis, and shows the values
 * at that moment: with the mouse, with a finger that slides along, or with the arrow keys. Also where
 * the user chooses which part of the axis to see (see `useGestures`, and the keys below). For bars, see
 * `BarStack`.
 */
export function Probe(props: Props) {
  const { label, length, view, zoom, stepMinutes, offset = 0, first, last } = props;
  const { usual = last } = props;
  const {
    isSpan = false,
    bottom,
    describe,
    readout,
    spanText,
    longestSpan,
    isFilling,
    children,
  } = props;
  const surface = zoom.charts;
  const position = usePosition({
    ...{ surface, view, offset, first, last, usual, isSpan },
    step: stepMinutes,
  });
  const { selected, said, startOf, nearest, select, leave } = position;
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
      const target = nearest(next);
      select(target);
      reveal(target);
    } else return;
    // The page would scroll as well. Escape has done its work if there was something to close.
    if (event.key !== 'Escape' || selected !== null) event.preventDefault();
  };

  const start = selected === null ? 0 : partOf(view, startOf(selected));
  const end = selected === null || !isSpan ? start : partOf(view, startOf(selected + 1));
  const marked =
    selection !== null
      ? {
          start: partOf(view, selection.from),
          end: partOf(view, selection.to),
          kind: isTooShort ? ('short' as const) : ('selection' as const),
        }
      : selected !== null
        ? { start, end }
        : null;
  const overlay =
    marked &&
    (selection !== null ? (
      <Overlay {...marked}>
        {!isTooShort && (
          <>
            <RoomFor texts={[longestSpan]} />
            {spanText(selection)}
          </>
        )}
      </Overlay>
    ) : (
      selected !== null && <Overlay {...marked}>{readout(selected)}</Overlay>
    ));
  return (
    <Surface
      {...{ surface, label, overlay, isFilling }}
      cursor={marked && <Cursor {...marked} bottom={bottom} />}
      help="矢印キーで時刻を選びます。「+」で拡大、「-」で縮小、「0」で全体を表示します。"
      // Where nothing has been measured yet, the position is after the last value.
      range={{
        min: Math.min(first, startOf(said)),
        max: Math.max(last, startOf(said)),
        now: startOf(said),
      }}
      text={describe(said)}
      handlers={{ ...handlers, onKeyDown: press, onFocus: position.hold, onBlur: leave }}
    >
      {children(selected)}
    </Surface>
  );
}
