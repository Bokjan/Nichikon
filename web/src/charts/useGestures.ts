import {
  type PointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { PLOT, readRem } from './geometry';
import { lengthOf, minuteAt, type Span, shortestSpan, spanAround, unlessWhole } from './span';
import type { Zoom } from './useZoom';

/** So far, a mouse can move during a click, and a finger while it rests. In pixels. */
const CLICK_PX = 4;
const REST_PX = 8;
/** After so long, a finger that rests does not want to move the charts, but to read them. */
export const LONG_PRESS_MS = 400;
/** A wheel does not say when it has stopped. */
export const WHEEL_END_MS = 200;
/** Closer to each other, two fingers are too inexact to tell a distance. */
const LEAST_DISTANCE_PX = 24;
/** Turning a wheel by this many pixels makes the span shorter or longer by the factor e. */
const WHEEL_PX = 100;
/** A wheel with steps sends more than this at once, which would be too much of a jump. */
const MOST_WHEEL_PX = 50;

type Gesture =
  /** The mouse marks a span. `to` is `null` as long as it can still be a click. */
  | { kind: 'select'; x: number; from: number; to: number | null }
  /** A finger on zoomed charts, of which nobody knows yet what it wants. */
  | { kind: 'wait'; x: number; y: number }
  /** A finger that slides over the values. */
  | { kind: 'read' }
  /** One or two fingers that hold `minute`. Without a distance, the length stays. */
  | { kind: 'hold'; minute: number; length: number; distance: number | null };

interface Point {
  readonly x: number;
  readonly y: number;
}

interface Options {
  /** Where everything happens. */
  surface: RefObject<HTMLElement | null>;
  /** Minutes on the whole axis. */
  length: number;
  stepMinutes: number;
  view: Span;
  zoom: Zoom;
  /** Shows the values at a minute. */
  read: (minute: number) => void;
  /** Shows none any more. */
  leave: () => void;
}

/**
 * What the mouse, fingers and a trackpad do on charts: show values, mark a span to look at, zoom with
 * two fingers, and move what is visible with one.
 *
 * Positions are kept in minutes of the axis and not in steps, so that new or finer values can come
 * while a gesture is going on.
 */
export function useGestures({ surface, length, stepMinutes, view, zoom, read, leave }: Options) {
  const [selection, setSelection] = useState<Span | null>(null);
  const gesture = useRef<Gesture | null>(null);
  const fingers = useRef(new Map<number, Point>());
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  /** Until a wheel counts as stopped. It is not that of a gesture, which can begin before. */
  const wheelTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  /** Several events can come before the next drawing, and each goes on from the one before. */
  const latest = useRef(view);
  useLayoutEffect(() => {
    latest.current = view;
  }, [view]);

  const isZoomed = zoom.span !== null;
  const limits = {
    axis: length,
    // After a change to coarser values, the span can be shorter than what these allow. It may stay so.
    shortest: Math.min(shortestSpan(stepMinutes), lengthOf(view)),
  };
  /** Where a position on the screen is in the plot, from 0 to 1. */
  const partAt = (x: number) => {
    const { left, width } = surface.current?.getBoundingClientRect() ?? { left: 0, width: 1 };
    const rem = readRem();
    return (x - left - PLOT.left * rem) / (width - (PLOT.left + PLOT.right) * rem);
  };
  const partWithin = (x: number) => Math.min(Math.max(partAt(x), 0), 1);
  const follow = (event: PointerEvent) => read(minuteAt(view, partAt(event.clientX)));
  const move = (span: Span) => {
    latest.current = span;
    zoom.move(lengthOf(span) < length ? span : null);
  };
  const settle = () => zoom.settle(unlessWhole(latest.current, length));

  const drop = useCallback(() => {
    clearTimeout(timer.current);
    gesture.current = null;
    setSelection(null);
  }, []);
  // Another period, or the end of the charts.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says that it is another one
  useEffect(
    () => () => {
      clearTimeout(wheelTimer.current);
      drop();
    },
    [zoom.key, drop],
  );

  /** Begins again with the fingers that are there, wherever these are by now. */
  const hold = () => {
    clearTimeout(timer.current);
    const [first, second] = fingers.current.values();
    if (!first) {
      gesture.current = null;
      settle();
      return;
    }
    const { center, distance } = measure(first, second);
    gesture.current = {
      kind: 'hold',
      minute: minuteAt(latest.current, partAt(center)),
      length: lengthOf(latest.current),
      distance,
    };
    leave();
  };

  const down = (event: PointerEvent<HTMLElement>) => {
    const { pointerId, clientX: x, clientY: y } = event;
    if (event.pointerType === 'mouse') {
      follow(event);
      // With Ctrl, it opens a menu on a Mac.
      if (event.button !== 0 || event.ctrlKey) return;
      // The end of the span may be outside, and the button may be released there.
      event.currentTarget.setPointerCapture(pointerId);
      gesture.current = { kind: 'select', x, from: minuteAt(view, partWithin(x)), to: null };
      return;
    }
    // The first one that touches the screen. Of others, the end has been missed.
    if (event.isPrimary) fingers.current.clear();
    fingers.current.set(pointerId, { x, y });
    if (fingers.current.size > 1) {
      hold();
    } else if (isZoomed) {
      gesture.current = { kind: 'wait', x, y };
      timer.current = setTimeout(() => {
        gesture.current = { kind: 'read' };
        read(minuteAt(view, partAt(x)));
      }, LONG_PRESS_MS);
    } else {
      gesture.current = { kind: 'read' };
      follow(event);
    }
  };

  const select = (event: PointerEvent, now: Extract<Gesture, { kind: 'select' }>) => {
    // The button has been released where nobody could tell.
    if ((event.buttons & 1) === 0) return drop();
    if (now.to === null && Math.abs(event.clientX - now.x) < CLICK_PX) return follow(event);
    now.to = minuteAt(view, partWithin(event.clientX));
    leave();
    setSelection(between(now.from, now.to));
  };

  const moveFinger = (event: PointerEvent) => {
    const { clientX: x, clientY: y } = event;
    fingers.current.set(event.pointerId, { x, y });
    const now = gesture.current;
    switch (now?.kind) {
      case 'read':
        return follow(event);
      case 'wait':
        if (Math.abs(x - now.x) > REST_PX) return hold();
        // To scroll the page, which is up to the browser.
        if (Math.abs(y - now.y) > REST_PX) drop();
        return;
      case 'hold': {
        const [first, second] = fingers.current.values();
        if (!first) return;
        const { center, distance } = measure(first, second);
        const factor = now.distance && distance ? now.distance / distance : 1;
        move(spanAround(now.minute, partAt(center), now.length * factor, limits));
      }
    }
  };

  const onMove = (event: PointerEvent) => {
    const now = gesture.current;
    if (now?.kind === 'select') select(event, now);
    else if (fingers.current.has(event.pointerId)) moveFinger(event);
    else follow(event);
  };

  const up = (event: PointerEvent) => {
    const now = gesture.current;
    if (now?.kind === 'select') {
      drop();
      if (now.to === null) return;
      const span = between(now.from, now.to);
      if (lengthOf(span) >= limits.shortest) zoom.settle(unlessWhole(span, length));
    } else {
      lift(event);
    }
  };
  const lift = ({ pointerId }: PointerEvent) => {
    if (!fingers.current.delete(pointerId)) return;
    if (gesture.current?.kind === 'hold') hold();
    else drop();
  };
  /** The browser has taken over, for example to scroll the page. */
  const cancel = (event: PointerEvent) => {
    if (gesture.current?.kind === 'select') drop();
    else lift(event);
    leave();
  };

  /** Comes after each release as well, when there is nothing left to end. */
  const lose = () => {
    if (gesture.current?.kind === 'select') drop();
  };

  /** A trackpad tells it as a wheel with Ctrl when two fingers move apart. */
  const turn = useEffectEvent((event: WheelEvent) => {
    // Without it, the page scrolls.
    if (!event.ctrlKey) return;
    // It would zoom the page.
    event.preventDefault();
    if (gesture.current) return;
    const pixels =
      event.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? event.deltaY : event.deltaY * 16;
    const turned = Math.min(Math.max(pixels, -MOST_WHEEL_PX), MOST_WHEEL_PX);
    zoomBy(Math.exp(turned / WHEEL_PX), event.clientX);
  });
  const zoomBy = (factor: number, x: number) => {
    const now = latest.current;
    if (factor >= 1 && lengthOf(now) >= length) return;
    const part = partWithin(x);
    const next = spanAround(minuteAt(now, part), part, lengthOf(now) * factor, limits);
    move(next);
    // The mouse is still there, and at the edges, there is another minute below it by now.
    read(minuteAt(next, part));
    // Everything else follows when it is over.
    clearTimeout(wheelTimer.current);
    wheelTimer.current = setTimeout(settle, WHEEL_END_MS);
  };
  /** Safari has its own events for the same, with the factor since the last start. */
  const scale = useRef(1);
  const stretch = useEffectEvent((event: Event) => {
    const { scale: next, clientX } = event as Event & { scale: number; clientX: number };
    event.preventDefault();
    // On an iPhone, they come besides those of the fingers, which have done it already.
    if (event.type === 'gesturechange' && !gesture.current) zoomBy(scale.current / next, clientX);
    scale.current = next;
  });
  /** Keeps the browser from scrolling with fingers that zoom or move the charts. */
  const claim = useEffectEvent((event: TouchEvent) => {
    const isOurs = gesture.current?.kind === 'hold' || event.targetTouches.length > 1;
    if (isOurs && event.cancelable) event.preventDefault();
  });
  useEffect(() => {
    const element = surface.current;
    if (!element) return;
    const listeners = {
      wheel: turn,
      touchmove: claim,
      gesturestart: stretch,
      gesturechange: stretch,
    };
    // Those of React cannot prevent anything.
    for (const [type, listener] of Object.entries(listeners)) {
      element.addEventListener(type, listener as EventListener, { passive: false });
    }
    return () => {
      for (const [type, listener] of Object.entries(listeners)) {
        element.removeEventListener(type, listener as EventListener);
      }
    };
  }, [surface]);

  const giveUp = useEffectEvent((event: KeyboardEvent) => {
    // One that closes a dialog has done its work.
    if (event.key !== 'Escape' || (event.target as Partial<Element>).closest?.('dialog')) return;
    if (gesture.current?.kind === 'select') return drop();
    zoom.settle(null);
  });
  const canEscape = selection !== null || isZoomed;
  useEffect(() => {
    if (!canEscape) return;
    // Anywhere, because a trackpad zooms without giving the focus to the charts.
    document.addEventListener('keydown', giveUp);
    return () => document.removeEventListener('keydown', giveUp);
  }, [canEscape]);

  return {
    selection,
    isTooShort: selection !== null && lengthOf(selection) < limits.shortest,
    handlers: {
      onPointerDown: down,
      onPointerMove: onMove,
      onPointerUp: up,
      onPointerCancel: cancel,
      onLostPointerCapture: lose,
    },
  };
}

/** In whole minutes, as it is written. */
function between(one: number, other: number): Span {
  return { from: Math.round(Math.min(one, other)), to: Math.round(Math.max(one, other)) };
}

/** The middle of two fingers and how far they are apart, or where a single one is. */
function measure(first: Point, second: Point | undefined) {
  if (!second) return { center: first.x, distance: null };
  const distance = Math.hypot(first.x - second.x, first.y - second.y);
  return { center: (first.x + second.x) / 2, distance: Math.max(distance, LEAST_DISTANCE_PX) };
}
