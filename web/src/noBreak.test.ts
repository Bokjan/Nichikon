import { expect, it, vi } from 'vitest';
import { formatDay, formatFullDay, formatMoment, formatMonth, tight, withUnit } from './format';

// Here it is about them. The other tests have ordinary spaces instead.
vi.unmock('./noBreak');

/** So that a failure can be read. */
const visible = (text: string) => text.replaceAll('\u00a0', '_').replaceAll('\u2060', '|');

it('keeps a number and its unit together', () => {
  expect(visible(withUnit(1, '分'))).toBe('1_分');
  expect(visible(withUnit('12:04', 'から'))).toBe('12:04_から');
  expect(visible(tight(0, '時'))).toBe('0|時');
});

it('keeps the parts of a date together, but not all of it', () => {
  expect(visible(formatDay('2026-12-24'))).toBe('12|月24|日（木）');
  expect(visible(formatFullDay('2026-12-24'))).toBe('2026|年12|月24|日（木）');
  expect(visible(formatMonth('2026-12-24'))).toBe('2026|年12|月');
  const moment = formatMoment('2026-12-23T12:04:00Z', 'Asia/Tokyo', Date.parse('2026-12-24'));
  expect(visible(moment)).toBe('12|月23|日 21:04');
});
