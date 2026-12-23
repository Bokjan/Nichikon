import { expect, it } from 'vitest';
import { retryDelay } from './retry';

it('doubles the delay up to half a minute, and leaves a quarter to chance', () => {
  const range = (failures: number) => [
    retryDelay(failures, () => 0),
    retryDelay(failures, () => 1),
  ];
  expect(range(0)).toEqual([750, 1000]);
  expect(range(1)).toEqual([1500, 2000]);
  expect(range(5)).toEqual([22_500, 30_000]);
  expect(range(5000)).toEqual([22_500, 30_000]);
});
