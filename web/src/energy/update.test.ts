import { expect, it } from 'vitest';
import { nextUpdate } from './update';

it('waits until 15 seconds after the next full minute', () => {
  const at = (time: string) =>
    new Date(nextUpdate(Date.parse(`2026-12-24T${time}Z`))).toISOString();
  expect(at('03:00:00')).toBe('2026-12-24T03:00:15.000Z');
  expect(at('03:00:14.999')).toBe('2026-12-24T03:00:15.000Z');
  expect(at('03:00:15')).toBe('2026-12-24T03:01:15.000Z');
  expect(at('23:59:59')).toBe('2026-12-25T00:00:15.000Z');
});
