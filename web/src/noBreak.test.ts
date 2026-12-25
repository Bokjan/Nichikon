import { expect, it, vi } from 'vitest';
import {
  formatDay,
  formatFullDay,
  formatMoment,
  formatMonth,
  person,
  sideBySide,
  withUnit,
} from './format';

// Here it is about them. The other tests have ordinary spaces instead.
vi.unmock('./noBreak');

/** So that a failure can be read. */
const visible = (text: string) => text.replaceAll('\u00a0', '_').replaceAll('\u2060', '|');

it('keeps a number and its unit together', () => {
  expect(visible(withUnit(1, '分'))).toBe('1|分');
  expect(visible(withUnit('12:04', 'から'))).toBe('12:04|から');
  expect(visible(withUnit(62, '%'))).toBe('62|%');
  expect(visible(person('alice'))).toBe('alice|さん');
});

it('has a space only before a unit in Latin letters', () => {
  expect(visible(withUnit('5.2', 'kWh'))).toBe('5.2_kWh');
  expect(visible(withUnit('5.2', 'kWhのうち'))).toBe('5.2_kWhのうち');
  expect(visible(withUnit('+3', 'pt'))).toBe('+3_pt');
});

it('lets a line end between two things beside each other', () => {
  expect(visible(sideBySide('昨日', '23:10'))).toBe('昨日 23:10');
});

it('keeps the parts of a date together, but not all of it', () => {
  expect(visible(formatDay('2026-12-24'))).toBe('12|月24|日（木）');
  expect(visible(formatFullDay('2026-12-24'))).toBe('2026|年12|月24|日（木）');
  expect(visible(formatMonth('2026-12-24'))).toBe('2026|年12|月');
  const moment = formatMoment('2026-12-23T12:04:00Z', 'Asia/Tokyo', Date.parse('2026-12-24'));
  expect(visible(moment)).toBe('12|月23|日 21:04');
});
