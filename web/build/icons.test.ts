import { readFileSync } from 'node:fs';
import { inflateSync } from 'node:zlib';
import { expect, it } from 'vitest';
import { APP_NAME } from '../src/name.ts';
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
  const [wall, roof] = svg.match(/<path .*/g) ?? [];
  if (!wall || !roof) throw new Error('no house');
  const sky = draw(svg.replace(/<(circle|path|rect x).*/g, ''), icon);
  /** How many points of a drawing are neither sky nor in the circle that is left. */
  const lost = (drawing: string, width: number) => {
    const pixels = draw(drawing, icon);
    let count = 0;
    for (let index = 0; index < icon.size ** 2; index++) {
      const [x, y] = [index % icon.size, Math.floor(index / icon.size)];
      if (x >= width || Math.hypot(x - icon.size / 2, y - icon.size / 2) <= icon.size * 0.4)
        continue;
      if ([0, 1, 2].some((at) => pixels[index * 4 + at] !== sky[index * 4 + at])) count++;
    }
    return count;
  };
  // The house goes on below and to the right, up to the edge. Its roof ends on the left.
  expect(lost(svg.replace(wall, '').replace(roof, ''), icon.size)).toBe(0);
  expect(lost(svg.replace(wall, ''), icon.size / 2)).toBe(0);
  expect(lost(svg, icon.size)).toBeGreaterThan(0);
  expect(draw(svg, icon).slice(-4)).not.toEqual(sky.slice(-4));
});

/** A small icon out of these forms, and the colour of one of its points. */
const SMALL = { name: '', size: 8, isFull: false, scale: 1 };
const paint = (forms: string, x: number, y: number) => {
  const pixels = draw(
    `<svg viewBox="0 0 8 8"><clipPath id="form"><rect width="8" height="8" /></clipPath>${forms}</svg>`,
    SMALL,
  );
  return [...pixels.slice((y * 8 + x) * 4, (y * 8 + x) * 4 + 3)];
};
const GROUND = '<rect width="8" height="8" fill="#000000" />';

it('draws each form where it is', () => {
  const circle = `${GROUND}<circle cx="4" cy="4" r="3" fill="#ffffff" />`;
  expect([paint(circle, 4, 4), paint(circle, 1, 1)]).toEqual([
    [255, 255, 255],
    [0, 0, 0],
  ]);
  const half = `${GROUND}<circle cx="4" cy="4" r="3" fill="#ffffff" fill-opacity="0.2" />`;
  expect(paint(half, 4, 4)).toEqual([51, 51, 51]);
  const area = `${GROUND}<path d="M4 0L8 4V8H0V4Z" fill="#ff0000" />`;
  expect([paint(area, 4, 4), paint(area, 0, 0), paint(area, 7, 0)]).toEqual([
    [255, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
  ]);
  // Open, so there is no line from its end to its start.
  const line = `${GROUND}<path d="M1 7L4 1L7 7" fill="none" stroke="#00ff00" stroke-width="1" stroke-linecap="round" stroke-linejoin="round" />`;
  expect([paint(line, 4, 1)[1], paint(line, 4, 6)[1]]).toEqual([expect.any(Number), 0]);
  expect(paint(line, 4, 1)[1]).toBeGreaterThan(100);
});

it('changes a colour from top to bottom', () => {
  const sky = `<linearGradient id="a" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1="0" y2="4"><stop offset="0" stop-color="#000000" /><stop offset="1" stop-color="#ff0000" /></linearGradient><rect width="8" height="8" fill="url(#a)" />`;
  expect([0, 1, 2, 3, 7].map((y) => paint(sky, 3, y)[0])).toEqual([32, 96, 159, 223, 255]);
  expect(() => paint(sky.replace('x2="0"', 'x2="8"'), 0, 0)).toThrow('top to bottom');
});

it('refuses what it cannot draw', () => {
  const [icon] = ICONS;
  if (!icon) throw new Error('missing');
  expect(() => draw(svg.replace('</svg>', '<ellipse rx="3" /></svg>'), icon)).toThrow('ellipse');
  expect(() => draw(svg.replace('#bcd0e3', 'red'), icon)).toThrow('red');
  expect(() => draw(svg.replace('Z"', 'c1 2 3 4 5 6Z"'), icon)).toThrow('unknown path');
  expect(() => draw(svg.replace('Z"', '"'), icon)).toThrow('closed');
  expect(() => draw(svg.replace('fill="none"', 'fill="#ffffff"'), icon)).toThrow('nothing in it');
  expect(() => paint('<circle cx="4" cy="4" r="3" fill="#ffffff" />', 0, 0)).toThrow('everything');
});

it('has bars in a tab that begin and end between pixels', () => {
  const tab = read('icon-tab.svg').toString();
  const bars = [...tab.matchAll(/<rect x="\d+" y="(\d+)" width="\d+" height="(\d+)"/g)];
  expect(bars).toHaveLength(2);
  // A tab has 16 pixels, so one of them is as high as two units.
  for (const [, y, height] of bars) expect([Number(y) % 2, Number(height) % 2]).toEqual([0, 0]);
  expect(readFileSync('index.html', 'utf8')).toContain('rel="icon" href="/icon-tab.svg"');
});

it('has the same name wherever the browser reads it', () => {
  expect([manifest.name, manifest.short_name]).toEqual([APP_NAME, APP_NAME]);
  expect(readFileSync('index.html', 'utf8')).toContain(`<title>${APP_NAME}</title>`);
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
