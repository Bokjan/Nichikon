import { act, render } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';
import { useSmooth } from './useSmooth';

const drawn: (readonly number[])[] = [];
const last = () => drawn.at(-1)?.[0] ?? Number.NaN;
let isStill: boolean;

function Example({ value }: { value: number }) {
  useSmooth([value, 0], (values) => void drawn.push(values));
  return null;
}
const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));

beforeEach(() => {
  vi.useFakeTimers();
  isStill = false;
  vi.stubGlobal('matchMedia', () => ({ matches: isStill }));
  drawn.length = 0;
});

it('begins with the first numbers, and goes to others in steps', () => {
  const { rerender } = render(<Example value={10} />);
  expect(drawn).toEqual([[10, 0]]);
  rerender(<Example value={50} />);
  expect(last()).toBe(10);
  pass(250);
  expect(last()).toBeGreaterThan(20);
  expect(last()).toBeLessThan(40);
  pass(400);
  expect(last()).toBe(50);
  // Then, nothing more has to be done.
  const count = drawn.length;
  pass(5000);
  expect(drawn).toHaveLength(count);
});

it('goes on from where it is if there are newer ones', () => {
  const { rerender } = render(<Example value={10} />);
  rerender(<Example value={50} />);
  pass(250);
  const between = last();
  rerender(<Example value={0} />);
  pass(20);
  expect(Math.abs(last() - between)).toBeLessThan(5);
  pass(600);
  expect(last()).toBe(0);
});

it('does nothing for the same numbers, and takes a single step for hardly any difference', () => {
  const { rerender } = render(<Example value={10} />);
  rerender(<Example value={10} />);
  expect(drawn).toHaveLength(1);
  rerender(<Example value={10.2} />);
  expect(drawn).toEqual([
    [10, 0],
    [10.2, 0],
  ]);
});

it('does not move for somebody who does not want that', () => {
  isStill = true;
  const { rerender } = render(<Example value={10} />);
  rerender(<Example value={50} />);
  expect(drawn).toEqual([
    [10, 0],
    [50, 0],
  ]);
});
