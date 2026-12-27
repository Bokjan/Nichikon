/*
 * Where everything in the picture is. All of it is here, in units that are pixels at the usual size and grow with a
 * large dashboard (`--px`), from the top left corner of the card.
 */

/** What the texts leave for the picture. */
export interface Room {
  /** Of the card, and from its edge to its content. */
  readonly width: number;
  readonly pad: number;
  /** Where the ground is. What is above it is the sky. */
  readonly ground: number;
  /** Between the ground and the names below it. */
  readonly depth: number;
  /** The texts of the sun, in the corner at the left. */
  readonly texts: { readonly top: number; readonly right: number; readonly bottom: number };
}

/** That of a dashboard of 1920 x 1080 beside the menu, for the moment before anything has been measured. */
export const USUAL_ROOM: Room = {
  width: 430,
  pad: 20,
  ground: 749,
  depth: 52,
  texts: { top: 92, right: 176, bottom: 179 },
};

export interface Point {
  readonly x: number;
  readonly y: number;
}

/** Something that stands on the ground, by its middle and how much larger than its drawing it is. */
export interface Standing {
  readonly x: number;
  readonly scale: number;
}

export interface Places {
  readonly room: Room;
  /** How large everything is that is not measured by the house. */
  readonly scale: number;
  readonly house: Standing;
  readonly pole: Standing;
  readonly battery: Standing;
  /** Half an ellipse from the left to the right, on which the sun and the moon go the other way. */
  readonly way: {
    readonly from: number;
    readonly to: number;
    readonly base: number;
    readonly top: number;
  };
  /** Radius of the sun. */
  readonly disc: number;
  /** Where the hills end in front of the sky. */
  readonly horizon: number;
  /** A high card, with more sky and higher hills. */
  readonly isTall: boolean;
}

/** The width that the picture was drawn for. */
const DRAWN_FOR = 432;
/** Below it, as on a phone, things are closer together. */
const SMALL = 380;
/** So much between the texts and the ground, and the house becomes larger. */
const TALL = 560;
/** Of the drawings, in their own units. */
const RIDGE = 164;
const HALF_BATTERY = 16;

const between = (least: number, value: number, most: number) =>
  Math.min(Math.max(value, least), most);

/** The sky gets what the rest leaves, and the way of the sun what the texts leave of the sky. */
export function placesOf(room: Room): Places {
  const { width, pad, ground, texts } = room;
  const isSmall = width < SMALL;
  const isTall = !isSmall && ground - texts.top > TALL;
  const scale = between(0.72, width / DRAWN_FOR, 1.16);
  const beside = isSmall ? (width / DRAWN_FOR) * 0.94 : 1.08 * scale;
  // It reaches to the battery on its right then. What stands beside it does not become larger.
  const house = { x: width / 2, scale: isTall ? beside * 1.13 : beside };
  const pole = {
    x: pad + (isTall ? 14 : 17) * beside,
    scale: isTall ? beside * 1.08 : beside,
  };
  const battery = { x: width - pad - (HALF_BATTERY + (isTall ? 0 : 3)) * beside, scale: beside };
  const disc = isSmall ? 11 : 17 * scale;
  // The sun comes out of the valley of the hills behind.
  const horizon = ground - (isTall ? 112 : 78) * house.scale;
  const common = { room, scale, house, pole, battery, disc, horizon, isTall };
  if (horizon - texts.bottom > 210) {
    // Around the texts. It goes down between the pole with its transformer and the house.
    const [from, to] = [pole.x + 19 * pole.scale + disc + 6, width - pad - disc * 0.6];
    // Not much higher than half as wide as the card, or it would seem to stand still at noon.
    const top = Math.max(texts.bottom + 44, horizon - (width / 2 - pad - 14) * 1.75);
    return { ...common, way: { from, to, base: horizon, top } };
  }
  // Beside the texts, above the house.
  const from = texts.right + disc + (isSmall ? 9 : 14);
  const to = width - pad - disc;
  const top = texts.top + disc;
  const ridge = ground - RIDGE * house.scale;
  // At least a little of a curve.
  const base = Math.max(ridge - (isSmall ? 50 : 66), top + 12);
  return { ...common, way: { from, to, base, top } };
}

/**
 * Where something is that has gone this part of its way, from 0 to 1. The house faces south and is seen from there, so
 * the east is on the right.
 */
export function onWay({ way: { from, to, base, top } }: Places, part: number): Point {
  const angle = Math.PI * part;
  return {
    x: (from + to) / 2 + ((to - from) / 2) * Math.cos(angle),
    y: base - (base - top) * Math.sin(angle),
  };
}

/** The light that falls from the sun on the panels: to where, how far, in which direction and how wide. */
export function lightOf(places: Places, sun: Point) {
  const { house, room } = places;
  // The middle of the panels.
  const [x, y] = [house.x + 14 * house.scale, room.ground - 134 * house.scale];
  const length = Math.hypot(x - sun.x, y - sun.y);
  const [dx, dy] = [(x - sun.x) / length, (y - sun.y) / length];
  // Half of what one sees of the panels from there: they are 160 wide and 34 high.
  const seen = (80 * Math.abs(dy) + 17 * Math.abs(dx)) * house.scale;
  return { x, y, length, dx, dy, half: Math.min(seen, length * 0.42) };
}

/** Below the ground: the strip of earth, and the lines in it. */
export function depthsOf({ scale, room }: Places) {
  const strip = Math.round(9 * scale);
  return { strip, line: strip + Math.round((room.width < SMALL ? 19 : 25) * scale) };
}

/** One digit after the point is enough for the eye, and keeps the document small. */
export const round = (value: number) => Math.round(value * 10) / 10;

/** For a scale, where a digit more can be seen. */
export const round3 = (value: number) => Math.round(value * 1000) / 1000;

/** Moves a drawing whose (0, 0) is the ground below its middle to its place. */
export const stand = ({ room }: Places, { x, scale }: Standing) =>
  `translate(${round(x)} ${round(room.ground)}) scale(${round3(scale)})`;
