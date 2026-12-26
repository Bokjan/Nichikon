import { useEffectEvent, useLayoutEffect, useRef } from 'react';

const DURATION_MS = 500;
/** Between two steps. More of them would only take more from a computer that shows this all day. */
const STEP_MS = 30;
/** What nobody would see moving is set at once. */
const LEAST = 0.4;

/**
 * Hands over numbers that go smoothly from the last ones to the new ones. If there are newer ones before that is
 * done, it goes on from where it is. Without React, since it does so for each picture on the screen.
 */
export function useSmooth(target: readonly number[], draw: (values: readonly number[]) => void) {
  const shown = useRef<readonly number[] | null>(null);
  const show = useEffectEvent((values: readonly number[]) => {
    shown.current = values;
    draw(values);
  });
  const key = target.join(' ');
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` says when the numbers are others
  useLayoutEffect(() => {
    const from = shown.current;
    const isFar = from?.some((value, index) => Math.abs(value - (target[index] ?? 0)) > LEAST);
    if (!from || !isFar || matchMedia('(prefers-reduced-motion: reduce)').matches) {
      show(target);
      return;
    }
    let start: number | null = null;
    let last = Number.NEGATIVE_INFINITY;
    const step = (now: number) => {
      start ??= now;
      const part = Math.min((now - start) / DURATION_MS, 1);
      if (part < 1) frame = requestAnimationFrame(step);
      if (part < 1 && now - last < STEP_MS) return;
      last = now;
      const eased = part * part * (3 - 2 * part);
      show(target.map((to, index) => (from[index] ?? to) + (to - (from[index] ?? to)) * eased));
    };
    let frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [key]);
}
