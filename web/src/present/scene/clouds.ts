import type { Places } from './places';
import { SHAPES } from './shapes';

/** One cloud: where the middle of its lower edge is, how wide it is, and which of the shapes it has. */
export interface Cloud {
  /** Other ones beside the texts than below them, or some would seem to go from one place to the other. */
  readonly key: string;
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly shape: keyof typeof SHAPES;
  /** How far away, from 0 to 1. What is far is smaller, lower, and more like the sky at the horizon. */
  readonly far: number;
  /** Left and right the other way round. */
  readonly isTurned?: boolean;
}

/** One that is only there with some cover. */
export interface ScatteredCloud extends Cloud {
  /** From how much of it on, and from how much on no longer. */
  readonly from: number;
  readonly until: number;
}

/** Before it is known how much room there is. */
type Placed<Of extends Cloud> = Omit<Of, 'key' | 'width'> & { readonly size: number };

/** How far a cloud goes to each side. */
export const DRIFT = 9;

/**
 * Where in the free part of the sky, from 0 to 1, and how wide at the usual size, from the back to the front. With more
 * than a few of them, there is a large one with others around it, and not more of the same. Those left of 0 are below
 * the texts.
 */
const BELOW: readonly Placed<ScatteredCloud>[] = [
  { from: 1, until: 41, x: 0.79, y: 0.3, size: 132, shape: 'round', far: 0 },
  { from: 15, until: 41, x: 0.17, y: 0.55, size: 80, shape: 'leaning', far: 0.2 },
  { from: 28, until: 41, x: 0.72, y: 0.84, size: 88, shape: 'flat', far: 0.45 },
  { from: 60, until: 101, x: 0.8, y: 0.8, size: 132, shape: 'round', far: 0.5 },
  { from: 41, until: 101, x: 0.44, y: 0.9, size: 84, shape: 'flat', far: 0.5 },
  { from: 41, until: 101, x: 0.17, y: 0.2, size: 72, shape: 'small', far: 0.15 },
  { from: 41, until: 101, x: 0.19, y: 0.68, size: 148, shape: 'round', far: 0.15, isTurned: true },
  { from: 41, until: 101, x: 0.8, y: -0.08, size: 136, shape: 'leaning', far: 0 },
  { from: 41, until: 101, x: 0.66, y: 0.48, size: 256, shape: 'large', far: 0 },
];
const BESIDE: readonly Placed<ScatteredCloud>[] = [
  { from: 1, until: 41, x: 0.77, y: 0.55, size: 84, shape: 'round', far: 0 },
  { from: 15, until: 41, x: -0.5, y: 1, size: 54, shape: 'flat', far: 0.4 },
  { from: 28, until: 41, x: 0.19, y: 0.86, size: 46, shape: 'small', far: 0.2 },
  { from: 60, until: 101, x: -0.45, y: 1.04, size: 84, shape: 'leaning', far: 0.4 },
  { from: 41, until: 101, x: 0.17, y: 0.6, size: 46, shape: 'small', far: 0.15 },
  { from: 41, until: 101, x: 0.77, y: 0.34, size: 70, shape: 'leaning', far: 0.05 },
  { from: 41, until: 101, x: 0.58, y: 1, size: 152, shape: 'large', far: 0 },
];

/** The ridge of the roof above the ground, in units of the house. */
const RIDGE = 164;

/** What is free above the roof: beside the texts, or below them where there is room for that. */
function freeOf({ room, house, way }: Places) {
  const { texts, width, ground } = room;
  const bottom = ground - RIDGE * house.scale;
  const isBelow = way.top > texts.bottom;
  return isBelow
    ? { isBelow, left: 0, right: width, top: texts.bottom + 14, bottom: bottom - 30 }
    : { isBelow, left: texts.right + 4, right: width, top: texts.top - 8, bottom: bottom - 4 };
}

/** How far above the texts of the sun a cloud beside them may reach. A little higher is the line above them. */
const ABOVE_TEXTS = 6;

export function cloudsOf(places: Places): readonly ScatteredCloud[] {
  const { isBelow, left, right, top, bottom } = freeOf(places);
  const { texts } = places.room;
  const [width, height] = [right - left, bottom - top];
  const scale = isBelow ? Math.min(width / 430, 1.2) : Math.min(width / 213, height / 105, 1.4);
  return (isBelow ? BELOW : BESIDE).map(({ x: across, y: down, size, ...cloud }, index) => {
    const wide = size * scale;
    const high = (wide / SHAPES[cloud.shape].width) * SHAPES[cloud.shape].height;
    let x = left + width * across;
    let y = top + height * down;
    // None of them reaches the texts, also when it moves: it is on their right, or below them.
    if (y - high < texts.bottom + 4) {
      if (x > texts.right) {
        x = Math.max(x, texts.right + DRIFT + wide / 2);
        // With much sky, a share of it is a long way up.
        y = Math.max(y, texts.top - ABOVE_TEXTS + high);
      } else y = texts.bottom + 4 + high;
    }
    return { ...cloud, key: `${isBelow ? 'below' : 'beside'}${index}`, width: wide, x, y };
  });
}

/**
 * An overcast sky, from the highest to the lowest: where across the card, and how wide in cards. What is far is lighter
 * here.
 */
const GREYS: readonly Placed<Cloud>[] = [
  { x: 0.84, y: 0.02, size: 0.96, shape: 'large', far: 0.15 },
  { x: 0.14, y: 0.32, size: 1.06, shape: 'large', far: 0.22, isTurned: true },
  { x: 0.84, y: 0.58, size: 1.12, shape: 'large', far: 0.32, isTurned: true },
  { x: 0.4, y: 0.92, size: 1.3, shape: 'large', far: 0.46 },
];

export function greysOf(places: Places): readonly Cloud[] {
  const { isBelow, left, top, bottom } = freeOf(places);
  const { width } = places.room;
  return GREYS.map(({ x, y, size, far, ...cloud }, index) => ({
    ...{ ...cloud, key: `grey${index}` },
    // Beside the texts, they are also behind them, and darker for that.
    far: isBelow ? far : far * 0.6,
    width: width * size,
    x: width * x + left * 0.2,
    y: top + (bottom - top) * y,
  }));
}

/** Where rain and snow come out of the ceiling: beside the texts, and below them. */
export function rainFrom(places: Places) {
  const { texts } = places.room;
  const { top, bottom, left } = freeOf(places);
  const y = top + (bottom - top) * 0.3;
  return { left, beside: Math.max(y, texts.bottom + 6), usual: y };
}
