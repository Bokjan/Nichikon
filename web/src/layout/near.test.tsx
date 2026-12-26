import { act, render } from '@testing-library/react';
import { useRef } from 'react';
import { beforeEach, expect, it, vi } from 'vitest';
import { useNear, useSeen } from './near';

/** Those that look at something at present. */
const observers = new Set<(entries: { isIntersecting: boolean }[]) => void>();
let rendered: boolean[];

beforeEach(() => {
  observers.clear();
  rendered = [];
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      tell: (entries: { isIntersecting: boolean }[]) => void;
      constructor(tell: (entries: { isIntersecting: boolean }[]) => void) {
        this.tell = tell;
      }
      observe() {
        observers.add(this.tell);
      }
      disconnect() {
        observers.delete(this.tell);
      }
    },
  );
});

const come = (...near: boolean[]) =>
  act(() => {
    for (const tell of observers) tell(near.map((isIntersecting) => ({ isIntersecting })));
  });

function Probe({ use }: { use: typeof useNear }) {
  const place = useRef<HTMLDivElement>(null);
  rendered.push(use(place));
  return <div ref={place} />;
}

it('follows what comes near and goes away again', () => {
  const { unmount } = render(<Probe use={useNear} />);
  come(true);
  expect(rendered.at(-1)).toBe(true);
  come(true, false);
  expect(rendered.at(-1)).toBe(false);
  unmount();
  expect(observers.size).toBe(0);
});

it('does not look any more once something has been seen', () => {
  render(<Probe use={useSeen} />);
  come(false);
  expect(rendered).toEqual([false]);
  expect(observers.size).toBe(1);
  come(true);
  expect(rendered.at(-1)).toBe(true);
  expect(observers.size).toBe(0);
});
