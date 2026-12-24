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
