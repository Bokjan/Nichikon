import { expect, it } from 'vitest';
import { visiblePart } from './geometry';

it('cuts off what is not visible', () => {
  expect(visiblePart(0.25, 0.75)).toEqual({ from: 0.25, width: 0.5 });
  expect(visiblePart(-0.5, 0.25)).toEqual({ from: 0, width: 0.25 });
  expect(visiblePart(0.75, 3)).toEqual({ from: 0.75, width: 0.25 });
  expect(visiblePart(-1, 2)).toEqual({ from: 0, width: 1 });
});
