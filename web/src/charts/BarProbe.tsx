import { type KeyboardEvent, type ReactNode, useRef } from 'react';
import { Cursor, Overlay, Surface } from './Surface';
import { usePosition } from './usePosition';
import { useReading } from './useReading';

export interface BarProbeProps {
  /** What the axis stands for. What was selected is gone with it, while the charts stay. */
  axis: string;
  /** How many places there are on the axis, which is the same for all charts. */
  count: number;
  /** The first one of which something can be known, and the last one. */
  first: number;
  last: number;
  /** The last one that has begun, if there is something to compare with after it. */
  usual?: number;
  /** Room for the numbers beside the charts, and below the last one, in rem. */
  left: number;
  bottom: number;
  /** What can be selected, and which keys do that, for screen readers. */
  label: string;
  help: string;
  /** How many places a large step has. */
  page: number;
  /** What is at a place, in words. */
  describe: (index: number) => string;
  /** The same to look at. `isHeld` says that it stays there, and can have something to press. */
  readout: (index: number, isHeld: boolean) => ReactNode;
  /** Goes to what is behind a place, if there is anything. */
  open: (index: number) => void;
  canOpen: (index: number) => boolean;
  isFilling?: boolean;
  /** The charts, with the selected place if there is one. */
  children: (index: number | null) => ReactNode;
}

/**
 * Lets the user pick a place in one or several charts with bars, as `Probe` does for lines. An axis has one place
 * for each bar, and there is no zoom: what is behind a bar shows more of it.
 */
export function BarProbe(props: BarProbeProps) {
  const { axis, count, first, last, usual = last, left, bottom, label, help, page } = props;
  const { describe, readout, open, canOpen, isFilling, children } = props;
  const surface = useRef<HTMLDivElement>(null);
  const position = usePosition({
    key: axis,
    surface,
    view: { from: 0, to: count },
    step: 1,
    first,
    last,
    usual,
    isSpan: true,
  });
  const { selected, said, nearest, select } = position;
  const reading = useReading({ key: axis, surface, position, count, left, open, canOpen });
  const { isHeld, leads, drop, handlers } = reading;

  const press = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const next = {
      ArrowLeft: said - 1,
      ArrowDown: said - 1,
      ArrowRight: said + 1,
      ArrowUp: said + 1,
      PageDown: said - page,
      PageUp: said + page,
      Home: first,
      End: last,
    }[event.key];
    if (event.key === 'Escape') drop();
    else if (event.key === 'Enter') open(said);
    else if (next !== undefined) select(nearest(next));
    else return;
    // The page would scroll as well. Escape has done its work if there was something to close.
    if (event.key !== 'Escape' || selected !== null) event.preventDefault();
  };

  const marked =
    selected === null ? null : { start: selected / count, end: (selected + 1) / count, left };
  const overlay = marked && selected !== null && (
    <Overlay {...marked} held={isHeld ? handlers : undefined}>
      {readout(selected, isHeld)}
    </Overlay>
  );
  return (
    <Surface
      {...{ surface, label, help, overlay, isFilling }}
      cursor={marked && <Cursor {...marked} bottom={bottom} />}
      range={{ min: first, max: last, now: said }}
      text={describe(said)}
      handlers={{ ...handlers, onKeyDown: press, onFocus: position.hold }}
      opens
      leads={leads}
    >
      {children(selected)}
    </Surface>
  );
}
