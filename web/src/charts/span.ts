/** A part of a time axis, in minutes since its start. */
export interface Span {
  readonly from: number;
  readonly to: number;
}

export function lengthOf({ from, to }: Span): number {
  return to - from;
}

/**
 * The shortest part that can be looked at: a quarter of an hour, and never less than six values. With
 * fewer, there would be no course to see.
 */
export function shortestSpan(stepMinutes: number): number {
  return Math.max(15, 6 * stepMinutes);
}

interface Limits {
  /** Length of the whole axis. */
  readonly axis: number;
  readonly shortest: number;
}

/**
 * The span of this length in which `minute` is at `part`, from 0 at its start to 1 at its end. Where the
 * axis does not go on, it stays within it, and the minute is somewhere else.
 */
export function spanAround(minute: number, part: number, length: number, limits: Limits): Span {
  const { axis, shortest } = limits;
  const fitting = Math.min(Math.max(length, shortest), axis);
  const from = Math.min(Math.max(minute - part * fitting, 0), axis - fitting);
  return { from, to: from + fitting };
}

/** Which minute is at a part of the span. */
export function minuteAt({ from, to }: Span, part: number): number {
  return from + part * (to - from);
}

/** Where a minute is in the span: from 0 to 1, or outside of that. */
export function partOf({ from, to }: Span, minute: number): number {
  return (minute - from) / (to - from);
}

/** Whether nobody could tell them apart. The same span is not always calculated in the same way. */
export function isSame(one: Span | null, other: Span | null): boolean {
  if (one === null || other === null) return one === other;
  return Math.abs(one.from - other.from) < 1e-6 && Math.abs(one.to - other.to) < 1e-6;
}

/** The span, or `null` for the whole axis. What is almost all of it is meant to be all of it. */
export function unlessWhole(span: Span, axis: number): Span | null {
  return lengthOf(span) > 0.95 * axis ? null : span;
}
