import {
  type MouseEvent,
  type PointerEvent,
  type RefObject,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from 'react';
import { partAt } from './geometry';
import type { Position } from './usePosition';

interface Options {
  surface: RefObject<HTMLElement | null>;
  position: Position;
  /** How many places there are, and room for the numbers beside the charts, in rem. */
  count: number;
  left: number;
  /** Goes to what is behind a place. */
  open: (index: number) => void;
}

/** A finger on the charts, and what was there before it came. */
interface Touch {
  readonly before: number | null;
  /** Whether it has been at more than one place. */
  hasMoved: boolean;
}

/**
 * What the mouse and fingers do on bars. With the mouse, the values are where it is, and a click leads to
 * what is behind the bar. A finger cannot show something without pressing, so its values stay when it
 * leaves, with a link beside them. They go away when it presses the same bar again, or anything else.
 *
 * Up and down, a finger scrolls the page, and two of them enlarge it: here, there is nothing to zoom.
 */
export function useReading({ surface, position, count, left, open }: Options) {
  const { selected, said, startOf, select, leave } = position;
  /** Whether the values stay by themselves. */
  const [isHeld, setHeld] = useState(false);
  const touch = useRef<Touch | null>(null);
  /** Where the button of the mouse was pressed. `null` if that was not the mouse. */
  const pressed = useRef<number | null>(null);

  const placeAt = (x: number) => partAt(surface.current, x, left) * count;
  const drop = () => {
    setHeld(false);
    leave();
  };

  const down = (event: PointerEvent) => {
    const place = placeAt(event.clientX);
    const isMouse = event.pointerType === 'mouse';
    pressed.current = isMouse ? Math.floor(place) : null;
    if (isMouse || !event.isPrimary) return;
    const before = isHeld ? selected : null;
    touch.current = { before, hasMoved: before !== Math.floor(place) };
    setHeld(true);
    select(place);
  };
  const move = (event: PointerEvent) => {
    const place = placeAt(event.clientX);
    if (event.pointerType === 'mouse') {
      setHeld(false);
      select(place);
    } else if (event.isPrimary && touch.current) {
      if (Math.floor(place) !== selected) touch.current.hasMoved = true;
      select(place);
    }
  };
  const up = (event: PointerEvent) => {
    if (event.pointerType === 'mouse' || !event.isPrimary) return;
    if (touch.current?.hasMoved === false) drop();
    touch.current = null;
  };
  /** The browser scrolls the page with the finger. It did not mean the bar that it touched. */
  const cancel = (event: PointerEvent) => {
    if (!event.isPrimary || !touch.current) return;
    const { before } = touch.current;
    touch.current = null;
    if (before === null) drop();
    else select(startOf(before));
  };
  const click = (event: MouseEvent) => {
    // One that comes from a program, such as a screen reader, is not at any place.
    if (event.detail === 0) return open(said);
    const place = Math.floor(placeAt(event.clientX));
    if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    if (pressed.current === place && place >= 0 && place < count) open(place);
  };
  /** After a long press. */
  const openMenu = (event: MouseEvent) => {
    if (touch.current) event.preventDefault();
  };

  const dropOutside = useEffectEvent((event: Event) => {
    // The link beside the values lies in the same element.
    if (!surface.current?.parentElement?.contains(event.target as Node)) drop();
  });
  useEffect(() => {
    if (!isHeld) return;
    document.addEventListener('pointerdown', dropOutside);
    return () => document.removeEventListener('pointerdown', dropOutside);
  }, [isHeld]);

  return {
    isHeld,
    drop,
    handlers: {
      onPointerDown: down,
      onPointerMove: move,
      onPointerUp: up,
      onPointerCancel: cancel,
      onPointerLeave: ({ pointerType }: PointerEvent) => pointerType === 'mouse' && drop(),
      onClick: click,
      onContextMenu: openMenu,
      // The link beside the values takes the focus as well, but only for a moment.
      onBlur: () => !isHeld && leave(),
    },
  };
}
