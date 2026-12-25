import { isFlowing } from '../format';
import type { Color, Series } from './option';

/**
 * To which part of its step a value belongs:
 *
 * - `moment`: to its start, as a single reading. This is the default.
 * - `average`: to all of it. It is drawn as a level line, so that nobody takes the way from one hour
 *   to the next for something that was measured.
 * - `end`: to its end, as the charge at the last reading.
 */
export type Meaning = 'moment' | 'average' | 'end';

/** Where in its step a value is drawn, from 0 to 1. That of an average is the middle of its line. */
export const PLACE: Record<Meaning, number> = { moment: 0, average: 0.5, end: 1 };

/** The colour of a series at a value. What goes both ways is in kW, and as near to 0 as its name says 「系統」 it is neither. */
export function colorAt({ color, above = color, below = color }: Series, value: number): Color {
  if (!isFlowing(value * 1000)) return color;
  return value > 0 ? above : below;
}
