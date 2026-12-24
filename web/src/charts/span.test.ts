import { expect, it } from 'vitest';
import { isSame, shortestSpan, spanAround, unlessWhole } from './span';

const limits = { axis: 1440, shortest: 15 };

it('keeps a minute where it is while the span becomes shorter or longer', () => {
  expect(spanAround(600, 0.5, 120, limits)).toEqual({ from: 540, to: 660 });
  expect(spanAround(600, 0.25, 200, limits)).toEqual({ from: 550, to: 750 });
});

it('stays within the axis, and is neither longer than that nor too short', () => {
  expect(spanAround(20, 0.5, 120, limits)).toEqual({ from: 0, to: 120 });
  expect(spanAround(1430, 0.5, 120, limits)).toEqual({ from: 1320, to: 1440 });
  expect(spanAround(600, 0.5, 9999, limits)).toEqual({ from: 0, to: 1440 });
  expect(spanAround(600, 0, 1, limits)).toEqual({ from: 600, to: 615 });
});

it('shows several values, however far they are apart', () => {
  expect([1, 15, 60].map(shortestSpan)).toEqual([15, 90, 360]);
});

it('takes almost all of the axis for all of it', () => {
  expect(unlessWhole({ from: 20, to: 1430 }, 1440)).toBeNull();
  expect(unlessWhole({ from: 0, to: 1300 }, 1440)).toEqual({ from: 0, to: 1300 });
});

it('does not tell spans apart that nobody could', () => {
  const span = { from: 100, to: 200 };
  expect(isSame(span, { from: 100 + 1e-9, to: 200 })).toBe(true);
  expect(isSame(span, { from: 100, to: 200.1 })).toBe(false);
  expect(isSame(span, null)).toBe(false);
  expect(isSame(null, null)).toBe(true);
});
