import type { Reading } from '../api/client';
import type { Key } from '../charts/parts';
import { formatPower, isFlowing, usedPower } from '../format';

/** Where a band begins or ends. */
export interface End {
  readonly name: string;
  readonly place: Key['place'];
  /** Never below 0. What flows the other way belongs to the other side, and is 0 here. */
  readonly watts: number | null;
}

type Powers = Pick<Reading, 'pv_power_w' | 'grid_power_w' | 'house_power_w' | 'battery_power_w'>;

const oneWay = (watts: number | null, sign: 1 | -1) =>
  watts === null ? null : Math.max(sign * watts, 0);

/** Where the power comes from. Battery, sun and grid have the same places here and in {@link targetsOf}. */
export const sourcesOf = (powers: Powers): readonly End[] => [
  { name: '放電', place: 'discharged', watts: oneWay(powers.battery_power_w, -1) },
  { name: '発電', place: 'solar', watts: oneWay(powers.pv_power_w, 1) },
  { name: '買電', place: 'grid', watts: oneWay(powers.grid_power_w, -1) },
];

/** Where it goes. */
export const targetsOf = (powers: Powers): readonly End[] => [
  { name: '充電', place: 'battery', watts: oneWay(powers.battery_power_w, 1) },
  { name: '消費', place: 'house', watts: usedPower(powers.house_power_w) },
  { name: '売電', place: 'sold', watts: oneWay(powers.grid_power_w, 1) },
];

const sumOf = (ends: readonly End[]) => ends.reduce((sum, { watts }) => sum + (watts ?? 0), 0);

/**
 * What flows through the middle, as it is written there. `null` if one of the four powers is not known, or if that
 * would contradict what is written above or below: they are not all measured at the same moment, so for a second or
 * two, what comes in can be more or less than what goes out. Between several numbers, a hundredth can be missing
 * because each of them is rounded, but a single one has to be the same.
 */
export function totalOf(sources: readonly End[], targets: readonly End[]): string | null {
  if ([...sources, ...targets].some(({ watts }) => watts === null)) return null;
  const total = formatPower(sumOf(sources));
  const fits = (ends: readonly End[]) => {
    const [first, ...others] = ends.filter(({ watts }) => isFlowing(watts));
    const isSame = !first || others.length > 0 || formatPower(first.watts) === total;
    return isSame && formatPower(sumOf(ends)) === total;
  };
  return fits(sources) && fits(targets) ? total : null;
}

/** All of this is in percent of the width of the picture. */
const CENTRES = [100 / 6, 50, 500 / 6];
/** Of a band at its end, so that it stays apart from the one beside it. */
const WIDEST_END = 27;
/** Of a band. This is what can still be seen of 0.01 kW. */
const THINNEST = 2;
/** Between two of them in the middle. */
const GAP = 0.8;
/** Of the middle: room for the longest total, and all there is from so many watts on. */
const NARROWEST = 48;
const WIDEST_FROM_W = 6000;

/** How wide the middle is. By the root, so that it also changes with what a house needs at night. */
export function widthOf(sources: readonly End[], targets: readonly End[]): number {
  const most = Math.max(sumOf(sources), sumOf(targets));
  return NARROWEST + (100 - NARROWEST) * Math.min(Math.sqrt(most / WIDEST_FROM_W), 1);
}

/** How many numbers a band has: left and right at its end, and left and right in the middle. */
export const EDGES = 4;

/**
 * The edges of the bands of one side, {@link EDGES} for each end. Together they are as wide as the middle, and each
 * has its share of their own sum: the two sides can differ a little. What does not flow, or is not known, has no
 * width, but still its place, from where it grows.
 */
export function edgesOf(ends: readonly End[], width: number): number[] {
  const count = ends.filter(({ watts }) => isFlowing(watts)).length;
  const sum = ends.reduce((sum, { watts }) => sum + (isFlowing(watts) ? watts : 0), 0);
  const room = width - (count - 1) * GAP - count * THINNEST;
  const widths = ends.map(({ watts }) => (isFlowing(watts) ? THINNEST + (room * watts) / sum : 0));
  const scale = Math.min(WIDEST_END / Math.max(...widths, WIDEST_END), 1);
  let left = (100 - width) / 2;
  return widths.flatMap((inner, index) => {
    const centre = CENTRES[index] ?? 50;
    if (inner === 0) return [centre, centre, left, left];
    const half = Math.max(inner * scale, THINNEST) / 2;
    const [from, to] = [left, left + inner];
    left = to + GAP;
    return [centre - half, centre + half, from, to];
  });
}

/** The outline of a band in a field of 100 x 100, with its end above or below the middle. Empty without a width. */
export function outlineOf(edges: readonly number[], isAbove: boolean): string {
  const [endLeft = 0, endRight = 0, left = 0, right = 0] = edges.map(
    (edge) => Math.round(edge * 100) / 100,
  );
  if (endLeft === endRight && left === right) return '';
  const [end, middle] = isAbove ? [0, 100] : [100, 0];
  return (
    `M${endLeft} ${end}C${endLeft} 50 ${left} 50 ${left} ${middle}` +
    `H${right}C${right} 50 ${endRight} 50 ${endRight} ${end}Z`
  );
}
