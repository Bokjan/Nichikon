import { act, fireEvent, screen } from '@testing-library/react';
import { vi } from 'vitest';
import { PLOT } from '../charts/geometry';

/** The plots are as wide as this, so that a pixel is a minute as long as a whole day is visible. */
const WIDTH = 1440;

/** Moves the mouse over the charts, from one part of what is visible to another one. */
function move(name: 'pointerDown' | 'pointerMove' | 'pointerUp', part: number): void {
  const surface = screen.getByRole('slider');
  vi.spyOn(surface, 'getBoundingClientRect').mockReturnValue({
    left: 0,
    width: WIDTH + (PLOT.left + PLOT.right) * 16,
  } as DOMRect);
  surface.setPointerCapture = () => {};
  const clientX = PLOT.left * 16 + part * WIDTH;
  const buttons = name === 'pointerUp' ? 0 : 1;
  fireEvent[name](surface, { pointerType: 'mouse', pointerId: 1, clientX, buttons });
}

/** Marks a part of the charts, without releasing the button. */
export function mark(from: number, to: number): void {
  move('pointerDown', from);
  move('pointerMove', to);
}

export function release(at: number): void {
  move('pointerUp', at);
}

/** Zooms into a part of what is visible, from 0 to 1. */
export function zoomTo(from: number, to: number): void {
  mark(from, to);
  release(to);
}

/** Zooms with a trackpad at the left edge: out, or in if it is negative. Until a while later, it goes on. */
export function turnWheel(deltaY: number): void {
  wheel({ deltaY, clientX: PLOT.left * 16, ctrlKey: true });
}

/** Moves zoomed charts by a multiple of what is visible, to what is later if it is positive. */
export function pushWheel(by: number): void {
  wheel({ deltaX: by * WIDTH });
}

function wheel(init: WheelEventInit): void {
  const event = new WheelEvent('wheel', { ...init, bubbles: true, cancelable: true });
  act(() => void screen.getByRole('slider').dispatchEvent(event));
}
