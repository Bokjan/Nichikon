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

/** Of what is shown as more than 0.00. So the sum of a single one is that one, and that of none is nothing. */
const sumOf = (ends: readonly End[]) =>
  ends.reduce((sum, { watts }) => sum + (isFlowing(watts) ? watts : 0), 0);

/** Whether all of one side is known. Otherwise, nobody knows either which share of it anything has. */
export const isKnown = (ends: readonly End[]) => ends.every(({ watts }) => watts !== null);

/**
 * In hundredths of a kW, as they are shown. The powers are not all measured at the same moment, so the two sides can
 * differ by this much without anything having changed (`docs/device-protocol.md`, 9.3).
 */
const USUAL_DIFFERENCE = 3;

/**
 * What flows through the middle, as it is written there: the sum of the sources. `null` if one of the four powers is
 * not known, or if that would contradict what is written above or below: when something is switched on, not all of
 * them know it yet, and nothing at all is never the same as a little.
 */
export function totalOf(sources: readonly End[], targets: readonly End[]): string | null {
  if (!isKnown(sources) || !isKnown(targets)) return null;
  const [come, go] = [sources, targets].map((ends) => Math.round(sumOf(ends) / 10)) as [
    number,
    number,
  ];
  const fits = Math.abs(come - go) <= USUAL_DIFFERENCE && come > 0 === go > 0;
  return fits ? formatPower(sumOf(sources)) : null;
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

/**
 * How wide the middle is. By the root, so that it also changes with what a house needs at night. A side of which
 * something is not known says nothing about it.
 */
export function widthOf(sources: readonly End[], targets: readonly End[]): number {
  const most = Math.max(...[sources, targets].filter(isKnown).map(sumOf), 0);
  return NARROWEST + (100 - NARROWEST) * Math.min(Math.sqrt(most / WIDEST_FROM_W), 1);
}

/** How many numbers a band has: left and right at its end, and left and right in the middle. */
export const EDGES = 4;

/**
 * The edges of the bands of one side, {@link EDGES} for each end. Together they are as wide as the middle, and each
 * has its share of their own sum: the two sides can differ a little. What does not flow has no width, but still its
 * place, from where it grows. If one of them is not known, none of them has a width: the others would seem to be all
 * there is.
 */
export function edgesOf(ends: readonly End[], width: number): number[] {
  const hasShares = isKnown(ends);
  const count = ends.filter(({ watts }) => isFlowing(watts)).length;
  const sum = sumOf(ends);
  const room = width - (count - 1) * GAP - count * THINNEST;
  const widths = ends.map(({ watts }) =>
    hasShares && isFlowing(watts) ? THINNEST + (room * watts) / sum : 0,
  );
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
