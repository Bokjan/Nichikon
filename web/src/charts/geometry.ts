/**
 * Where the plot is inside of a chart. Fixed, so that charts below each other have the same time
 * axis, and so that what lies on top of them (see `Probe`) knows where the values are. In rem, since
 * the numbers beside it grow with the text size that the user has chosen.
 */
export const PLOT = { left: 2.125, right: 1, top: 0.5 };
/** The same if the numbers have up to five digits. */
export const WIDE_LEFT = 2.75;
/** Room for the hours below the plot. */
export const HOURS_HEIGHT = 1.5;
/** Without them, half of the lowest number of the axis still needs room. */
export const NO_HOURS_HEIGHT = 0.5;
/** Room above or below bars that are cut off, for their values. */
export const CUT_HEIGHT = 1.25;

/** Where a part of the visible axis, from 0 to 1, is for the style sheets. */
export function leftAt(part: number, left = PLOT.left): string {
  return `calc(${left}rem + (100% - ${left + PLOT.right}rem) * ${part})`;
}

/** How wide a part of the visible axis is. */
export function widthOf(part: number, left = PLOT.left): string {
  return `calc((100% - ${left + PLOT.right}rem) * ${part})`;
}

/** Where a height in a plot is from the top of its chart, from 0 at the top of the plot to 1 at the bottom. */
export function topAt(part: number, top: number, bottom: number): string {
  return `calc(${top}rem + (100% - ${top + bottom}rem) * ${part})`;
}

/** Where a position on the screen is in the plot of these charts, from 0 to 1, or outside of that. */
export function partAt(charts: Element | null, x: number, left = PLOT.left): number {
  const box = charts?.getBoundingClientRect() ?? { left: 0, width: 1 };
  const rem = readRem();
  return (x - box.left - left * rem) / (box.width - (left + PLOT.right) * rem);
}

/** What is visible of something between two places, which can begin before that and end after it. */
export function visiblePart(start: number, end: number): { from: number; width: number } {
  const from = Math.max(start, 0);
  return { from, width: Math.min(end, 1) - from };
}

/** Pixels in a rem. */
export function readRem(): number {
  return Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
}
