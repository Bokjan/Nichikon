import { type Bulge, outlineOf, ridgeOf } from './outline';

/**
 * A cloud, and the round parts of it that have a lit side, from the back to the front. Its lower edge is at 0, and what is
 * up is negative.
 */
interface Shape {
  readonly width: number;
  readonly height: number;
  readonly outline: string;
  readonly puffs: readonly Bulge[];
  /** A lower row of them in front, as one outline. Empty for a small cloud. */
  readonly front: string;
}

const shapeOf = (
  width: number,
  height: number,
  around: readonly Bulge[],
  puffs: readonly Bulge[],
  front: readonly Bulge[],
): Shape => ({
  width,
  height,
  outline: outlineOf(around),
  puffs,
  front: ridgeOf(front),
});

export const SHAPES = {
  large: shapeOf(
    200,
    74,
    [
      [12, -10, 10, 7],
      [34, -23, 17, 7],
      [66, -42, 28, 7],
      [103, -49, 24, 7],
      [135, -33, 21, 7],
      [163, -19, 15, 7],
      [186, -8, 8, 60],
      [152, -58, 58, 90],
      [100, -76, 77, 90],
      [48, -52, 52, 60],
    ],
    [
      [103, -49, 24],
      [66, -42, 28],
      [135, -33, 21],
      [34, -23, 17],
      [163, -19, 15],
    ],
    [
      [44, 0, 13],
      [70, -11, 20],
      [103, -17, 22],
      [135, -9, 17],
      [160, 0, 11],
    ],
  ),
  round: shapeOf(
    120,
    52,
    [
      [11, -8, 8, 6],
      [31, -20, 16, 6],
      [58, -31, 21, 6],
      [85, -20, 17, 6],
      [108, -8, 8, 50],
      [84, -46, 47, 70],
      [38, -40, 40, 50],
    ],
    [
      [58, -31, 21],
      [85, -20, 17],
      [31, -20, 16],
    ],
    [
      [36, 1, 11],
      [59, -7, 16],
      [84, -2, 12],
    ],
  ),
  leaning: shapeOf(
    124,
    55,
    [
      [8, -6, 6, 6],
      [26, -13, 12, 6],
      [48, -22, 15, 6],
      [76, -34, 21, 6],
      [103, -19, 16, 6],
      [117, -7, 7, 40],
      [86, -44, 45, 70],
      [38, -36, 36, 50],
    ],
    [
      [76, -34, 21],
      [48, -22, 15],
      [103, -19, 16],
      [26, -13, 12],
    ],
    [
      [40, 2, 11],
      [63, -7, 15],
      [89, -6, 15],
      [108, 2, 9],
    ],
  ),
  small: shapeOf(
    64,
    28,
    [
      [8, -6, 6, 5],
      [23, -13, 11, 5],
      [41, -15, 13, 5],
      [56, -7, 7, 30],
      [32, -42, 42, 30],
    ],
    [
      [41, -15, 13],
      [23, -13, 11],
    ],
    [],
  ),
  flat: shapeOf(
    100,
    22,
    [
      [5, -3, 3, 5],
      [20, -8, 7, 5],
      [40, -12, 10, 5],
      [62, -8, 9, 5],
      [81, -5, 6, 5],
      [94, -3, 3, 60],
      [66, -60, 60, 90],
      [28, -46, 46, 50],
    ],
    [
      [40, -12, 10],
      [62, -8, 9],
      [20, -8, 7],
    ],
    [],
  ),
} satisfies Record<string, Shape>;
