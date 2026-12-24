import { readFile, writeFile } from 'node:fs/promises';
import { crc32, deflateSync } from 'node:zlib';

/**
 * Draws the icons for home screens from `public/icon.svg`. To be run with `pnpm icons` after that has been
 * changed; a test fails if the pictures do not fit it any more.
 *
 * The icon consists of rectangles, and nothing else is understood here. So no program for pictures has to be
 * installed, and the result is the same on every computer.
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
  { name: 'icon-maskable-512.png', size: 512, isFull: true, scale: 0.8 },
  // iOS rounds the corners itself, and would show transparent ones in black.
  { name: 'apple-touch-icon.png', size: 180, isFull: true, scale: 1 },
];

interface Rectangle {
  x: number;
  y: number;
  width: number;
  height: number;
  radius: number;
  colour: number[];
}

/** Edges are as smooth as this many points in each direction make them. */
const SAMPLES = 4;

function parse(svg: string): { width: number; rectangles: Rectangle[] } {
  const [, size] = /viewBox="0 0 (\d+) \1"/.exec(svg) ?? [];
  const rest = svg.replace(/<\/?svg[^>]*>|<title>[^<]*<\/title>|<rect [^>]*\/>/g, '').trim();
  if (!size || rest) throw new Error(`only a square of rectangles is understood, not ${rest}`);
  const rectangles = [...svg.matchAll(/<rect ([^>]*)\/>/g)].flatMap(([, text = '']) => {
    const attributes = new Map([...text.matchAll(/([\w-]+)="([^"]*)"/g)].map(([, k, v]) => [k, v]));
    const number = (name: string) => Number(attributes.get(name) ?? 0);
    const [x, y, width, height] = [number('x'), number('y'), number('width'), number('height')];
    const [radius, line] = [number('rx'), number('stroke-width') / 2];
    const grown = (by: number, colour: string): Rectangle => ({
      x: x - by,
      y: y - by,
      width: width + 2 * by,
      height: height + 2 * by,
      radius: radius + by,
      colour: parseColour(colour),
    });
    const [fill, stroke] = [attributes.get('fill') ?? '', attributes.get('stroke')];
    // A line is a larger rectangle with a smaller one in the colour of the background on top.
    if (fill === 'none' && stroke) return [grown(line, stroke), grown(-line, background(svg))];
    return [grown(0, fill)];
  });
  return { width: Number(size), rectangles };
}

/** The first rectangle fills the whole icon. */
const background = (svg: string) => /<rect [^>]*fill="([^"]*)"/.exec(svg)?.[1] ?? '';

function parseColour(text: string): number[] {
  const digits = /^#(?:([\da-f]{6})|([\da-f]{3}))$/.exec(text);
  if (!digits) throw new Error(`unknown colour: ${text}`);
  const long = digits[1] ?? [...(digits[2] ?? '')].map((digit) => digit + digit).join('');
  return [0, 2, 4].map((at) => Number.parseInt(long.slice(at, at + 2), 16));
}

function contains(shape: Rectangle, x: number, y: number): boolean {
  const { width, height, radius } = shape;
  // Distance to the inner rectangle on whose corners the round ones have their centres.
  const outside = (value: number, start: number, length: number) =>
    Math.max(start + radius - value, value - (start + length - radius), 0);
  const [dx, dy] = [outside(x, shape.x, width), outside(y, shape.y, height)];
  return dx * dx + dy * dy <= radius * radius && isWithin(shape, x, y);
}

const isWithin = ({ x: left, y: top, width, height }: Rectangle, x: number, y: number) =>
  x >= left && x < left + width && y >= top && y < top + height;

/** Four bytes for each point: red, green, blue and how much covers what is behind. */
export function draw(svg: string, { size, isFull, scale }: IconFile): Uint8Array {
  const { width, rectangles } = parse(svg);
  const [ground, ...others] = rectangles;
  if (!ground) throw new Error('an empty icon');
  const pixels = new Uint8Array(size * size * 4);
  const middle = width / 2;
  const place = (point: number) => ((point / size) * width - middle) / scale + middle;
  for (let index = 0; index < size * size; index++) {
    const [column, row] = [index % size, Math.floor(index / size)];
    const sum = [0, 0, 0];
    let count = 0;
    for (let sample = 0; sample < SAMPLES * SAMPLES; sample++) {
      const x = place(column + ((sample % SAMPLES) + 0.5) / SAMPLES);
      const y = place(row + (Math.floor(sample / SAMPLES) + 0.5) / SAMPLES);
      const top = others.findLast((shape) => contains(shape, x, y));
      const colour = top ?? (isFull || contains(ground, x, y) ? ground : null);
      if (!colour) continue;
      count++;
      for (const channel of [0, 1, 2])
        sum[channel] = (sum[channel] ?? 0) + (colour.colour[channel] ?? 0);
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
