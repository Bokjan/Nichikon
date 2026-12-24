import {
  type MouseEvent,
  type PointerEvent,
  type RefObject,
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
/** What a wheel counts in lines instead of pixels. */
const LINE_PX = 16;
/** A wheel with steps sends more than this at once, which would be too much of a jump. */
const MOST_WHEEL_PX = 50;

type Gesture =
  /** The mouse marks a span. `to` is `null` as long as it can still be a click. */
  | { kind: 'select'; pointer: number; x: number; from: number; to: number | null }
  /** A finger on zoomed charts, of which nobody knows yet what it wants. */
  | { kind: 'wait'; x: number; y: number }
  /** A finger that slides over the values. */
  | { kind: 'read' }
  /** One or two fingers that hold `minute`. Without a distance, the length stays. */
  | { kind: 'hold'; minute: number; length: number; distance: number | null };

/**
 * What a wheel does until it stops: zoom, move the charts sideways, or whatever the browser does with it.
 * With the fingers on a trackpad, the direction is not exact, and the first one counts.
 */
type Turn = 'zoom' | 'move' | 'browser';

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
  /** Until a finger has rested long enough. */
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const turn = useRef<Turn | null>(null);
  /** Until the wheel counts as stopped. */
  const turnTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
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
  const isBusy = () => gesture.current !== null || fingers.current.size > 0;

  /** Ends the gesture, whichever it is, and leaves the charts as they are by now. */
  const end = () => {
    clearTimeout(timer.current);
    const isHeld = gesture.current?.kind === 'hold';
    gesture.current = null;
    setSelection(null);
    if (isHeld) settle();
  };
  const stopAll = useEffectEvent(() => {
    clearTimeout(turnTimer.current);
    turn.current = null;
    end();
  });
  // Another period, or the end of the charts.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says that it is another one
  useEffect(() => () => stopAll(), [zoom.key]);

  /** Begins again with the fingers that are there, wherever these are by now. */
  const hold = () => {
    clearTimeout(timer.current);
    const [first, second] = fingers.current.values();
    if (!first) return;
    const { center, distance } = measure(first, second);
    gesture.current = {
      kind: 'hold',
      minute: minuteAt(latest.current, partAt(center)),
      length: lengthOf(latest.current),
      distance,
    };
    leave();
  };

  const press = (event: PointerEvent<HTMLElement>) => {
    const { pointerId: pointer, clientX: x } = event;
    follow(event);
    // With Ctrl, it opens a menu on a Mac.
    if (event.button !== 0 || event.ctrlKey) return;
    // The end of the span may be outside, and the button may be released there.
    event.currentTarget.setPointerCapture(pointer);
    gesture.current = { kind: 'select', pointer, x, from: minuteAt(view, partWithin(x)), to: null };
  };

  const touch = (event: PointerEvent) => {
    const { clientX: x, clientY: y } = event;
    // The first one that touches the screen. Of others, the end has been missed.
    if (event.isPrimary) fingers.current.clear();
    fingers.current.set(event.pointerId, { x, y });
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

  // Some computers have a mouse and a touchscreen. Whichever comes second is ignored until the first
  // one has ended.
  const down = (event: PointerEvent<HTMLElement>) => {
    if (event.pointerType !== 'mouse') {
      if (gesture.current?.kind !== 'select') touch(event);
    } else if (fingers.current.size === 0) press(event);
  };

  const select = (event: PointerEvent, now: Extract<Gesture, { kind: 'select' }>) => {
    // The button has been released where nobody could tell.
    if ((event.buttons & 1) === 0) return end();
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
      case 'wait': {
        const [across, along] = [Math.abs(x - now.x), Math.abs(y - now.y)];
        if (Math.hypot(across, along) <= REST_PX) return;
        // Rather up or down than sideways is meant for the page, which the browser scrolls. Hardly anybody
        // does that in a straight line.
        return across > along ? hold() : end();
      }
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
    if (now?.kind === 'select') {
      if (event.pointerId === now.pointer) select(event, now);
    } else if (fingers.current.has(event.pointerId)) moveFinger(event);
    // Not a finger that has been ignored, nor a mouse beside one that has not.
    else if (event.pointerType !== 'touch' && fingers.current.size === 0) follow(event);
  };

  const lift = (event: PointerEvent) => {
    const now = gesture.current;
    if (now?.kind === 'select') {
      if (event.pointerId === now.pointer) end();
      return;
    }
    if (!fingers.current.delete(event.pointerId)) return;
    if (now?.kind === 'hold' && fingers.current.size > 0) hold();
    else end();
  };
  const up = (event: PointerEvent) => {
    const now = gesture.current;
    lift(event);
    if (now?.kind !== 'select' || event.pointerId !== now.pointer || now.to === null) return;
    const span = between(now.from, now.to);
    if (lengthOf(span) >= limits.shortest) zoom.settle(unlessWhole(span, length));
  };
  /** The mouse or a finger is not over the charts any more. */
  const out = ({ pointerType }: PointerEvent) => {
    if (pointerType !== 'mouse' || fingers.current.size === 0) leave();
  };
  /** The browser has taken over, for example to scroll the page. */
  const cancel = (event: PointerEvent) => {
    lift(event);
    out(event);
  };
  /** Comes after each release as well, when there is nothing left to end. */
  const lose = (event: PointerEvent) => {
    if (gesture.current?.kind === 'select') lift(event);
  };
  /** After a long press. The one of the right button of a mouse stays. */
  const openMenu = (event: MouseEvent) => {
    const { pointerType } = event.nativeEvent as Partial<globalThis.PointerEvent>;
    const isPressed = pointerType === 'touch' || pointerType === 'pen';
    if (isPressed || fingers.current.size > 0) event.preventDefault();
  };

  const zoomBy = (factor: number, x: number) => {
    const now = latest.current;
    const part = partWithin(x);
    show(spanAround(minuteAt(now, part), part, lengthOf(now) * factor, limits), part);
  };
  const moveBy = (pixels: number, x: number) => {
    const now = latest.current;
    const visible = lengthOf(now);
    const from = minuteAt(now, partAt(x + pixels) - partAt(x));
    show(spanAround(from, 0, visible, { axis: length, shortest: visible }), partWithin(x));
  };
  /** The mouse is still at `part`, where there can be another minute by now. */
  const show = (span: Span, part: number) => {
    move(span);
    read(minuteAt(span, part));
  };
  /** What a turn of the wheel means that is not one with Ctrl. */
  const judge = (across: number, along: number): Turn =>
    lengthOf(latest.current) < length && Math.abs(across) > Math.abs(along) ? 'move' : 'browser';
  /** Everything else follows when the wheel has stopped. */
  const wait = () => {
    clearTimeout(turnTimer.current);
    turnTimer.current = setTimeout(() => {
      turn.current = null;
      // Fingers that have come meanwhile do so when they leave.
      if (gesture.current?.kind !== 'hold') settle();
    }, WHEEL_END_MS);
  };
  const onWheel = useEffectEvent((event: WheelEvent) => {
    const unit = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? 1 : LINE_PX;
    const [x, y] = [event.deltaX * unit, event.deltaY * unit];
    // With Shift, most browsers turn it by themselves.
    const [across, along] = event.shiftKey && x === 0 ? [y, 0] : [x, y];
    // A trackpad tells it with Ctrl when two fingers move apart.
    if (event.ctrlKey) turn.current = 'zoom';
    else if (turn.current === null || turn.current === 'zoom') turn.current = judge(across, along);
    wait();
    if (turn.current === 'browser') return;
    // It would zoom the page, or go back to the one before. Also where the charts cannot go on.
    event.preventDefault();
    if (isBusy()) return;
    if (turn.current === 'move') return moveBy(across, event.clientX);
    const turned = Math.min(Math.max(y, -MOST_WHEEL_PX), MOST_WHEEL_PX);
    zoomBy(Math.exp(turned / WHEEL_PX), event.clientX);
  });
  /** Safari has its own events for two fingers on a trackpad, with the factor since the last start. */
  const scale = useRef(1);
  const stretch = useEffectEvent((event: Event) => {
    const { scale: next, clientX } = event as Event & { scale: number; clientX: number };
    event.preventDefault();
    // On an iPhone, they come besides those of the fingers, which have done it already.
    if (event.type === 'gesturechange' && !isBusy()) {
      turn.current = 'zoom';
      wait();
      zoomBy(scale.current / next, clientX);
    }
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
      wheel: onWheel,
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
    const isSelecting = gesture.current?.kind === 'select';
    end();
    if (!isSelecting) zoom.settle(null);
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
      onPointerLeave: out,
      onContextMenu: openMenu,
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
