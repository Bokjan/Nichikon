import { type Places, round } from './places';

/** One cloud: where its middle is, how wide it is, and which of the shapes it has. */
export interface Cloud {
  /** From how much cover on it is there. */
  readonly from: number;
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly shape: 0 | 1;
}

/**
 * From how much cover on, where in the free part of the sky, from 0 to 1, how large, and which shape. Below the texts
 * there is room for more of them than beside the texts, where they would become one heap.
 */
const BELOW = [
  { from: 1, x: 0.84, y: 0.2, size: 0.8, shape: 0 },
  { from: 15, x: 0.2, y: 0.5, size: 0.62, shape: 1 },
  { from: 28, x: 0.62, y: 0.78, size: 0.5, shape: 0 },
  { from: 41, x: 0.36, y: 0.12, size: 1.35, shape: 1 },
  { from: 41, x: 0.8, y: 0.48, size: 1.6, shape: 0 },
  { from: 60, x: 0.1, y: 0.8, size: 1.2, shape: 0 },
] as const;
const BESIDE = [
  { from: 1, x: 0.86, y: 0.3, size: 0.62, shape: 0 },
  { from: 15, x: 0.16, y: 0.62, size: 0.5, shape: 1 },
  { from: 41, x: 0.34, y: 0.34, size: 0.95, shape: 1 },
  { from: 41, x: 0.78, y: 0.76, size: 1.1, shape: 0 },
] as const;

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

export function cloudsOf(places: Places): readonly Cloud[] {
  const { isBelow, left, right, top, bottom } = freeOf(places);
  const usual = Math.min((right - left) * 0.36, 118);
  return (isBelow ? BELOW : BESIDE).map(({ from, x, y, size, shape }) => {
    const width = usual * size;
    // None of them reaches the texts, also when it moves.
    const least = isBelow ? 0 : left + width / 2 + DRIFT;
    return {
      ...{ from, shape, width },
      x: Math.max(left + (right - left) * x, least),
      y: top + (bottom - top) * y,
    };
  });
}

/** How far a cloud goes to each side. */
export const DRIFT = 9;

/** The ceiling of an overcast sky, in layers from the farthest to the nearest. */
const LAYERS = [
  { reach: 0.66, bump: 104 },
  { reach: 0.38, bump: 138 },
  { reach: 0.1, bump: 116 },
] as const;

/** As a path that is wider than the card by {@link DRIFT} on each side, and how high it is. */
export function ceilingOf(places: Places): readonly { path: string; height: number }[] {
  const { texts, width } = places.room;
  const { top, bottom, left } = freeOf(places);
  return LAYERS.map(({ reach, bump }, layer) => {
    const usual = top + (bottom - top) * reach;
    // Not across the texts, but below them.
    const besideTexts = Math.max(usual, texts.bottom + 12 - layer * 3);
    const size = bump * Math.min(places.scale, 1);
    const edge = width + 2 * DRIFT;
    let path = `M0 0V${round(besideTexts)}`;
    let height = 0;
    for (let x = 0, index = layer; x < edge; index++) {
      // Always the same, but without an order that one sees.
      const across = size * (0.45 + 1.1 * ((index * 0.618) % 1));
      const lift = ((index * 0.38) % 1) * 0.22 * size;
      x = Math.min(x + across, edge);
      const y = (x < left + DRIFT ? besideTexts : usual) - lift;
      path += `A${round(across * 0.52)} ${round(across * 0.3)} 0 0 0 ${round(x)} ${round(y)}`;
      height = Math.max(height, y + across * 0.3);
    }
    return { path: `${path}V0z`, height: Math.ceil(Math.max(height, besideTexts + size * 0.5)) };
  });
}

/** Where rain and snow come out of the ceiling: beside the texts, and below them. */
export function rainFrom(places: Places) {
  const { texts } = places.room;
  const { top, bottom, left } = freeOf(places);
  const y = top + (bottom - top) * 0.3;
  return { left, beside: Math.max(y, texts.bottom + 6), usual: y };
}
