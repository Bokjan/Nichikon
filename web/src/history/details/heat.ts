import type { EnergyItem } from '../../api/client';
import { formatEnergy } from '../../format';
import { amountOf, HOURS, type Hour } from './knownHours';

/** Steps of colour above nothing. */
export const STEPS = 6;
/** What a cell is if it has no step: hatched, or left empty because there is nothing to know. */
export const [UNKNOWN, EMPTY] = [-1, -2];

/** In Wh. With less, the numbers with one decimal would not tell them apart. */
const SIZES = [1, 2, 3, 4, 5, 6, 8, 10, 15, 20, 30, 40, 50, 60, 80, 100, 150, 200].map(
  (size) => size * 100,
);
/**
 * So many of the values are within the steps, and the others count for the last one. Otherwise, a single hour, such
 * as one in which a car was charged, would make all others look alike.
 */
const WITHIN = 0.99;

export interface Heat {
  /** One for each hour of each day, day by day: a step from 0 up, {@link UNKNOWN} or {@link EMPTY}. */
  readonly cells: Int8Array;
  /** How much a step is, in Wh. The first one begins above nothing, and the last one has no end. */
  readonly size: number;
}

/** What a place has: mostly one hour, two if the clocks go back, and none if they go forward or later than now. */
export function placesOf(hours: readonly Hour[], days: number): (readonly Hour[])[] {
  const places: Hour[][] = Array.from({ length: days * HOURS }, () => []);
  for (const hour of hours) places[hour.day * HOURS + hour.hour]?.push(hour);
  return places;
}

/** How much there was in an hour of the clock. If it came twice, on average. `null` if that is not known. */
export function meanOf(
  place: readonly Hour[],
  of: (item: EnergyItem) => number | null,
): number | null {
  const values = place.map((hour) => amountOf(hour, of)).filter((value) => value !== null);
  return values.length === 0 ? null : values.reduce((a, b) => a + b, 0) / values.length;
}

/** What is shown as 0.0 is nothing. */
export const isNothing = (value: number) => Number(formatEnergy(value)) === 0;

export function heatOf(
  places: readonly (readonly Hour[])[],
  of: (item: EnergyItem) => number | null,
): Heat {
  const values = places.map((place) => meanOf(place, of));
  const some = values.filter((value) => value !== null && !isNothing(value)) as number[];
  const size = sizeOf(some);
  const cells = Int8Array.from(places, (place, index) => {
    const value = values[index] ?? null;
    if (value === null) return isEmpty(place) ? EMPTY : UNKNOWN;
    return stepOf(value, size);
  });
  return { cells, size };
}

/** Which step of colour an amount has, from 0 for nothing up to {@link STEPS}. */
export const stepOf = (value: number, size: number) =>
  isNothing(value) ? 0 : Math.min(Math.floor(value / size) + 1, STEPS);

/** Whether there is nothing that could be missing. */
const isEmpty = (place: readonly Hour[]) =>
  place.every(({ known }) => known === 'open' || known === 'before');

/** How much a step has to be for some amounts above nothing. */
export function sizeOf(some: readonly number[]): number {
  const values = [...some].sort((a, b) => a - b);
  const most = values[Math.ceil(values.length * WITHIN) - 1] ?? 0;
  return SIZES.find((size) => size * STEPS >= most) ?? (SIZES.at(-1) as number);
}
