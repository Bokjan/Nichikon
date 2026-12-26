import { readFile, writeFile } from 'node:fs/promises';
import { crc32, deflateSync } from 'node:zlib';

/**
 * Draws the icons for home screens from `public/icon.svg`. To be run with `pnpm icons` after that has been
 * changed; a test fails if the pictures do not fit it any more. The one for tabs is a drawing of its own.
 *
 * An icon consists of rectangles, circles, areas with straight edges and lines with round corners, each in a
 * colour or in one that changes from top to bottom. Nothing else is understood here. So no program for
 * pictures has to be installed, and the result is the same on every computer.
 */

export interface IconFile {
  readonly name: string;
  readonly size: number;
  /** Whether the background fills the corners as well, for systems that cut out a form of their own. */
  readonly isFull: boolean;
  /** Size of the drawing within the picture. */
  readonly scale: number;
}

export const ICONS: readonly IconFile[] = [
  { name: 'icon-192.png', size: 192, isFull: false, scale: 1 },
  { name: 'icon-512.png', size: 512, isFull: false, scale: 1 },
  // Android may cut off all but the circle in the middle, whose diameter is 80 % of the width.
  { name: 'icon-maskable-512.png', size: 512, isFull: true, scale: 0.76 },
  // iOS rounds the corners itself, and would show transparent ones in black.
  { name: 'apple-touch-icon.png', size: 180, isFull: true, scale: 1 },
];

/** Red, green and blue. */
type Colour = readonly number[];

/** Whatever has a colour, and an answer to whether a point is in it. */
interface Shape {
  readonly colourAt: (y: number) => Colour;
  readonly opacity: number;
  readonly contains: Contains;
}

type Contains = (x: number, y: number) => boolean;

interface Drawing {
  readonly width: number;
  /** What the icon is cut out of, with its round corners. */
  readonly form: Contains;
  /** From the lowest one, which fills everything. */
  readonly shapes: readonly Shape[];
}

type Point = readonly [number, number];

/** Edges are as smooth as this many points in each direction make them. */
const SAMPLES = 4;

const GRADIENT = /<linearGradient ([^>]*)>(.*?)<\/linearGradient>/gs;
const FORM = /<clipPath id="form"><rect ([^>]*)\/><\/clipPath>/;
const SHAPE = /<(rect|circle|path) ([^>]*)\/>/g;

function parse(svg: string): Drawing {
  const [, size] = /viewBox="0 0 (\d+) \1"/.exec(svg) ?? [];
  const [, form] = FORM.exec(svg) ?? [];
  const inner = svg.replace(/<!--.*?-->|<title>[^<]*<\/title>/gs, '').replace(FORM, '');
  const drawn = inner.replace(GRADIENT, '');
  const rest = drawn
    .replace(/<\/?svg[^>]*>|<g clip-path="url\(#form\)">|<\/g>/g, '')
    .replace(SHAPE, '')
    .trim();
  if (!size || !form || rest) {
    throw new Error(`only a square of simple forms is understood, not ${rest}`);
  }
  const gradients = new Map(
    [...inner.matchAll(GRADIENT)].map(([, own = '', stops = '']) => {
      const attributes = attributesOf(own);
      return [`url(#${attributes.get('id')})`, gradient(attributes, stops)];
    }),
  );
  const shapes = [...drawn.matchAll(SHAPE)].map(([, kind = '', text = '']): Shape => {
    const attributes = attributesOf(text);
    const isLine = attributes.has('stroke');
    const paint = attributes.get(isLine ? 'stroke' : 'fill') ?? '';
    const colour = gradients.has(paint) ? undefined : parseColour(paint);
    return {
      colourAt: gradients.get(paint) ?? (() => colour ?? []),
      opacity: Number(attributes.get('fill-opacity') ?? 1),
      contains: isLine ? line(attributes) : area(kind, attributes),
    };
  });
  return { width: Number(size), form: rectangle(attributesOf(form)), shapes };
}

type Attributes = ReadonlyMap<string | undefined, string | undefined>;

const attributesOf = (text: string): Attributes =>
  new Map([...text.matchAll(/([\w-]+)="([^"]*)"/g)].map(([, name, value]) => [name, value]));

const numberOf = (attributes: Attributes, name: string) => Number(attributes.get(name) ?? 0);

/** From one colour at the top to another one at the bottom, which go on above and below. */
function gradient(attributes: Attributes, text: string): Shape['colourAt'] {
  const stops = [...text.matchAll(/<stop offset="([01])" stop-color="([^"]*)" \/>/g)];
  const [from, to] = stops.map(([, , colour = '']) => parseColour(colour));
  const isSimple =
    attributes.get('gradientUnits') === 'userSpaceOnUse' &&
    attributes.get('x1') === attributes.get('x2') &&
    stops.map(([, offset]) => offset).join() === '0,1';
  if (!isSimple || !from || !to) throw new Error('a gradient has to go from top to bottom');
  const [top, bottom] = [numberOf(attributes, 'y1'), numberOf(attributes, 'y2')];
  return (y) => {
    const part = Math.min(Math.max((y - top) / (bottom - top), 0), 1);
    return from.map((value, channel) => value + ((to[channel] ?? 0) - value) * part);
  };
}

function area(kind: string, attributes: Attributes): Contains {
  if (kind === 'rect') return rectangle(attributes);
  if (kind === 'path') return polygon(attributes);
  const [cx, cy, r] = [
    numberOf(attributes, 'cx'),
    numberOf(attributes, 'cy'),
    numberOf(attributes, 'r'),
  ];
  return (x, y) => (x - cx) ** 2 + (y - cy) ** 2 <= r * r;
}

function rectangle(attributes: Attributes): Contains {
  const [left, top] = [numberOf(attributes, 'x'), numberOf(attributes, 'y')];
  const [width, height] = [numberOf(attributes, 'width'), numberOf(attributes, 'height')];
  const radius = numberOf(attributes, 'rx');
  // Distance to the inner rectangle on whose corners the round ones have their centres.
  const outside = (value: number, start: number, length: number) =>
    Math.max(start + radius - value, value - (start + length - radius), 0);
  return (x, y) => {
    if (x < left || x >= left + width || y < top || y >= top + height) return false;
    const [dx, dy] = [outside(x, left, width), outside(y, top, height)];
    return dx * dx + dy * dy <= radius * radius;
  };
}

/** Everything from which a line to the right crosses the edge an odd number of times. */
function polygon(attributes: Attributes): Contains {
  const { points, isClosed } = pointsOf(attributes.get('d') ?? '');
  if (!isClosed) throw new Error('an area has to be closed');
  const edges = edgesOf(points, true);
  return (x, y) =>
    edges.filter(
      ([[x0, y0], [x1, y1]]) => y0 > y !== y1 > y && x < x0 + ((x1 - x0) * (y - y0)) / (y1 - y0),
    ).length %
      2 ===
    1;
}

/** Everything that is not further away from the path than half of the width of its line. */
function line(attributes: Attributes): Contains {
  const { points, isClosed } = pointsOf(attributes.get('d') ?? '');
  const isRound =
    attributes.get('stroke-linejoin') === 'round' &&
    (isClosed || attributes.get('stroke-linecap') === 'round');
  if (attributes.get('fill') !== 'none' || !isRound) {
    throw new Error('a line has to have round corners and nothing in it');
  }
  const edges = edgesOf(points, isClosed);
  const half = numberOf(attributes, 'stroke-width') / 2;
  return (x, y) => edges.some(([from, to]) => distance([x, y], from, to) <= half * half);
}

const edgesOf = (points: readonly Point[], isClosed: boolean): (readonly [Point, Point])[] =>
  points.flatMap((from, index) => {
    const to = points[index + 1] ?? (isClosed ? points[0] : undefined);
    return to ? [[from, to] as const] : [];
  });

/** The corners of a path. It has straight lines only: M, L, H, V and Z, from the corner of the picture. */
function pointsOf(path: string): { points: Point[]; isClosed: boolean } {
  const steps = [...path.matchAll(/([MLHV])([-\d., ]+)/g)];
  const isClosed = path.endsWith('Z');
  if (steps.map(([step]) => step).join('') + (isClosed ? 'Z' : '') !== path) {
    throw new Error(`unknown path: ${path}`);
  }
  let [x, y] = [0, 0];
  const points = steps.map(([, command, text = '']): Point => {
    const [first = 0, second = 0] = text.trim().split(/[ ,]+/).map(Number);
    if (command !== 'V') x = first;
    if (command === 'V') y = first;
    else if (command !== 'H') y = second;
    return [x, y];
  });
  return { points, isClosed };
}

/** From a point to the nearest one of a line between two others, multiplied by itself. */
function distance([x, y]: Point, [x0, y0]: Point, [x1, y1]: Point): number {
  const [dx, dy] = [x1 - x0, y1 - y0];
  const along = ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy);
  const part = Math.min(Math.max(along, 0), 1);
  return (x - x0 - part * dx) ** 2 + (y - y0 - part * dy) ** 2;
}

function parseColour(text: string): Colour {
  const digits = /^#(?:([\da-f]{6})|([\da-f]{3}))$/.exec(text);
  if (!digits) throw new Error(`unknown colour: ${text}`);
  const long = digits[1] ?? [...(digits[2] ?? '')].map((digit) => digit + digit).join('');
  return [0, 2, 4].map((at) => Number.parseInt(long.slice(at, at + 2), 16));
}

/** Four bytes for each point: red, green, blue and how much covers what is behind. */
export function draw(svg: string, { size, isFull, scale }: IconFile): Uint8Array {
  const { width, form, shapes } = parse(svg);
  const fromTop = shapes.toReversed();
  const pixels = new Uint8Array(size * size * 4);
  const middle = width / 2;
  const place = (point: number) => ((point / size) * width - middle) / scale + middle;
  // What fills everything also does so around the drawing.
  const inside = (value: number) => Math.min(Math.max(value, 0), width - 1);
  for (let index = 0; index < size * size; index++) {
    const [column, row] = [index % size, Math.floor(index / size)];
    const sum = [0, 0, 0];
    let count = 0;
    for (let sample = 0; sample < SAMPLES * SAMPLES; sample++) {
      const x = place(column + ((sample % SAMPLES) + 0.5) / SAMPLES);
      const y = place(row + (Math.floor(sample / SAMPLES) + 0.5) / SAMPLES);
      if (!isFull && !form(x, y)) continue;
      count++;
      // From the top down, until nothing can be seen through.
      let left = 1;
      for (const shape of fromTop) {
        const isGround = shape === shapes[0];
        if (!(isGround ? shape.contains(inside(x), inside(y)) : shape.contains(x, y))) continue;
        const colour = shape.colourAt(y);
        for (const channel of [0, 1, 2]) {
          sum[channel] = (sum[channel] ?? 0) + (colour[channel] ?? 0) * shape.opacity * left;
        }
        left *= 1 - shape.opacity;
        if (left === 0) break;
      }
      if (left > 0) throw new Error('the first form has to fill everything');
    }
    if (count === 0) continue;
    pixels.set(
      [...sum.map((value) => Math.round(value / count)), (255 * count) / SAMPLES ** 2],
      index * 4,
    );
  }
  return pixels;
}

/** The lines of a PNG, each with the number of its filter in front: 2, the difference to the line above. */
export function toLines(pixels: Uint8Array, size: number): Buffer {
  const length = size * 4;
  const lines = Buffer.alloc((length + 1) * size);
  for (let row = 0; row < size; row++) {
    lines[row * (length + 1)] = 2;
    for (let at = 0; at < length; at++) {
      const above = row > 0 ? (pixels[(row - 1) * length + at] ?? 0) : 0;
      lines[row * (length + 1) + 1 + at] = (pixels[row * length + at] ?? 0) - above;
    }
  }
  return lines;
}

function toPng(pixels: Uint8Array, size: number): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const content = Buffer.concat([Buffer.from(type), data]);
    const [length, check] = [Buffer.alloc(4), Buffer.alloc(4)];
    length.writeUInt32BE(data.length);
    check.writeUInt32BE(crc32(content));
    return Buffer.concat([length, content, check]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  // 8 bits for each of four channels.
  header.set([8, 6], 8);
  return Buffer.concat([
    Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(toLines(pixels, size), { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

if (import.meta.main) {
  const directory = new URL('../public/', import.meta.url);
  const svg = await readFile(new URL('icon.svg', directory), 'utf8');
  for (const icon of ICONS) {
    await writeFile(new URL(icon.name, directory), toPng(draw(svg, icon), icon.size));
  }
}
