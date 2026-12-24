import { readFileSync } from 'node:fs';
import { inflateSync } from 'node:zlib';
import { expect, it } from 'vitest';
import { draw, ICONS, toLines } from './icons.ts';

const read = (name: string) => readFileSync(`public/${name}`);
const svg = read('icon.svg').toString();
const manifest = JSON.parse(read('manifest.webmanifest').toString());

/** The size, and the lines as they are before they are compressed. */
function open(png: Buffer) {
  const start = png.indexOf('IDAT');
  const length = png.readUInt32BE(start - 4);
  const lines = inflateSync(png.subarray(start + 4, start + 4 + length));
  return { width: png.readUInt32BE(16), height: png.readUInt32BE(20), lines };
}

it.each(ICONS)('$name fits the icon', (icon) => {
  const { width, height, lines } = open(read(icon.name));
  expect([width, height]).toEqual([icon.size, icon.size]);
  // Otherwise run `pnpm icons`. Not compared by `expect`, which would write out all of it.
  expect(lines.equals(toLines(draw(svg, icon), icon.size))).toBe(true);
});

/** Whether the corner and the middle are covered. */
const cover = (name: string) => {
  const icon = ICONS.find((icon) => icon.name === name);
  if (!icon) throw new Error(name);
  const pixels = draw(svg, icon);
  const middle = (icon.size * icon.size) / 2 + icon.size / 2;
  return [pixels[3], pixels[middle * 4 + 3]];
};

it('has round corners only where no system cuts them', () => {
  expect(cover('icon-192.png')).toEqual([0, 255]);
  expect(cover('icon-maskable-512.png')).toEqual([255, 255]);
  expect(cover('apple-touch-icon.png')).toEqual([255, 255]);
});

it('keeps the drawing inside of what Android leaves', () => {
  const icon = ICONS.find(({ name }) => name === 'icon-maskable-512.png');
  if (!icon) throw new Error('missing');
  const pixels = draw(svg, icon);
  const ground = pixels.slice(0, 3).join();
  for (let index = 0; index < icon.size ** 2; index++) {
    const [x, y] = [index % icon.size, Math.floor(index / icon.size)];
    const isOutside = Math.hypot(x - icon.size / 2, y - icon.size / 2) > icon.size * 0.4;
    if (isOutside && pixels.slice(index * 4, index * 4 + 3).join() !== ground) {
      throw new Error(`something is drawn at ${x}, ${y}`);
    }
  }
});

it('refuses what it cannot draw', () => {
  const [icon] = ICONS;
  if (!icon) throw new Error('missing');
  expect(() => draw(svg.replace('</svg>', '<circle r="3" /></svg>'), icon)).toThrow('circle');
  expect(() => draw(svg.replace('#1d2b3a', 'red'), icon)).toThrow('red');
  expect(() => draw(svg.replace('Z"', 'c1 2 3 4 5 6Z"'), icon)).toThrow('unknown path');
  expect(() => draw(svg.replace('fill="none"', 'fill="#ffffff"'), icon)).toThrow('a line');
});

it('names the icons in the manifest as they are', () => {
  const icons: { src: string; sizes: string; purpose?: string }[] = manifest.icons;
  for (const { src, sizes, purpose } of icons) {
    const icon = ICONS.find(({ name }) => `/${name}` === src);
    expect(sizes).toBe(`${icon?.size}x${icon?.size}`);
    expect(purpose === 'maskable').toBe(icon?.isFull);
  }
  expect(icons.map(({ sizes }) => sizes)).toEqual(expect.arrayContaining(['192x192', '512x512']));
  expect(manifest).toMatchObject({ start_url: '/', scope: '/', display: 'standalone', lang: 'ja' });
});
