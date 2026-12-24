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
  /** What the axis stands for. What was touched or pressed in another one means nothing in this one. */
  key: string;
  surface: RefObject<HTMLElement | null>;
  position: Position;
  /** How many places there are, and room for the numbers beside the charts, in rem. */
  count: number;
  left: number;
  /** Where something on the screen is, if there is more than one place above each other. */
  locate?: (x: number, y: number) => number;
  /** Goes to what is behind a place, if there is anything. */
  open: (index: number) => void;
  canOpen: (index: number) => boolean;
}

/** A finger on the charts, and what was there before it came. */
interface Touch {
  readonly key: string;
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
export function useReading(options: Options) {
  const { key, surface, position, count, left, open, canOpen } = options;
  const { locate = (x: number) => partAt(surface.current, x, left) * count } = options;
  const { selected, said, startOf, select, leave } = position;
  /** On which axis the values stay by themselves. */
  const [held, setHeld] = useState<string | null>(null);
  const isHeld = held === key;
  /** Whether a click would lead anywhere from where the mouse is. */
  const [leads, setLeads] = useState(false);
  const touch = useRef<Touch | null>(null);
  const touched = () => (touch.current?.key === key ? touch.current : null);
  /** Where the button of the mouse was pressed, and on which axis. `null` if that was not the mouse. */
  const pressed = useRef<{ key: string; place: number } | null>(null);

  const placeAt = ({ clientX, clientY }: MouseEvent) => locate(clientX, clientY);
  const drop = () => {
    setHeld(null);
    leave();
  };

  const down = (event: PointerEvent) => {
    const place = placeAt(event);
    const isMouse = event.pointerType === 'mouse';
    pressed.current = isMouse ? { key, place: Math.floor(place) } : null;
    if (isMouse || !event.isPrimary) return;
    const before = isHeld ? selected : null;
    touch.current = { key, before, hasMoved: before !== Math.floor(place) };
    setHeld(key);
    select(place);
  };
  const move = (event: PointerEvent) => {
    const place = placeAt(event);
    if (event.pointerType === 'mouse') {
      setHeld(null);
      setLeads(canOpen(Math.floor(place)));
      select(place);
      return;
    }
    const touch = touched();
    if (!event.isPrimary || !touch) return;
    if (Math.floor(place) !== selected) touch.hasMoved = true;
    select(place);
  };
  const up = (event: PointerEvent) => {
    if (event.pointerType === 'mouse' || !event.isPrimary) return;
    if (touched()?.hasMoved === false) drop();
    touch.current = null;
  };
  /** The browser scrolls the page with the finger. It did not mean the bar that it touched. */
  const cancel = (event: PointerEvent) => {
    const { before } = touched() ?? {};
    if (!event.isPrimary || before === undefined) return;
    touch.current = null;
    if (before === null) drop();
    else select(startOf(before));
  };
  const click = (event: MouseEvent) => {
    // One that comes from a program, such as a screen reader, is not at any place.
    if (event.detail === 0) return open(said);
    const place = Math.floor(placeAt(event));
    if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    if (pressed.current?.key !== key || pressed.current.place !== place) return;
    if (canOpen(place)) open(place);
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
    leads,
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
