import { memo, useLayoutEffect, useRef } from 'react';
import styles from './Canvas.module.css';
import { useLook } from './look';
import { type Edges, edgesOf } from './shades';

export interface HeatCanvasProps {
  /** A step of colour for each cell, column by column from the top down. Below 0 as in `hatched`. */
  readonly cells: Int8Array;
  /** How many cells are above each other. */
  readonly rows: number;
  readonly shades: readonly string[];
  /** The value of a cell that is hatched. Other values below 0 leave it empty. */
  readonly hatched: number;
}

/**
 * Cells in steps of colour. Whoever uses it describes them in words, and has their colours from `useShades`.
 *
 * Not with ECharts: there, each cell would be an object that can be pointed at and styled, and the colours would
 * need a component more. These are nothing but rectangles, and a year of them has to be there at once.
 */
export default memo(function HeatCanvas(props: HeatCanvasProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const look = useLook();
  // biome-ignore lint/correctness/useExhaustiveDependencies: the colours of the hatching depend on the look
  useLayoutEffect(() => {
    const element = canvas.current;
    const host = element?.parentElement;
    if (!element || !host) return;
    const paint = () => {
      const { width, height } = host.getBoundingClientRect();
      // Setting them makes it empty as well.
      element.width = Math.round(width * look.resolution);
      element.height = Math.round(height * look.resolution);
      const context = element.getContext('2d');
      if (context) draw(context, props, look.resolution, getComputedStyle(host));
    };
    // At once, since paper does not wait: a dark page is printed in light colours.
    paint();
    const observer = new ResizeObserver(paint);
    observer.observe(host);
    return () => observer.disconnect();
  }, [props.cells, props.rows, props.shades, props.hatched, look]);
  return (
    <div className={styles.chart} aria-hidden="true">
      <canvas ref={canvas} className={styles.canvas} />
    </div>
  );
});

type Context = CanvasRenderingContext2D;

function draw(
  context: Context,
  { cells, rows, shades, hatched }: HeatCanvasProps,
  scale: number,
  style: CSSStyleDeclaration,
) {
  const { width, height } = context.canvas;
  const [across, down] = [edgesOf(width, cells.length / rows, scale), edgesOf(height, rows, scale)];
  const fill = (color: string | CanvasPattern, isMeant: (cell: number) => boolean) => {
    context.fillStyle = color;
    cells.forEach((cell, index) => {
      if (!isMeant(cell)) return;
      const [x, y] = [spanOf(across, Math.floor(index / rows)), spanOf(down, index % rows)];
      context.fillRect(x.from, y.from, x.length, y.length);
    });
  };
  for (const [step, color] of shades.entries()) fill(color, (cell) => cell === step);
  // On a grey as light as none of the colours: of a single hour, there is not one line to be seen.
  fill(style.getPropertyValue('--unknown').trim(), (cell) => cell === hatched);
  const hatching = hatch(context, style.getPropertyValue('--border-control').trim(), scale);
  if (hatching) fill(hatching, (cell) => cell === hatched);
}

function spanOf({ at, gap }: Edges, index: number) {
  const [from = 0, to = 0] = [at[index], at[index + 1]];
  return { from, length: to - from - gap };
}

/** The same lines as where other charts have no measurements. */
function hatch(context: Context, color: string, scale: number): CanvasPattern | null {
  const size = Math.round(6 * scale);
  const tile = document.createElement('canvas');
  tile.width = size;
  tile.height = size;
  const lines = tile.getContext('2d');
  if (!lines) return null;
  lines.strokeStyle = color;
  lines.lineWidth = 1.25 * scale;
  // Also over the corners, so that the lines go on in the next tile.
  for (const shift of [-size, 0, size]) {
    lines.moveTo(shift - scale, size + scale);
    lines.lineTo(shift + size + scale, -scale);
  }
  lines.stroke();
  return context.createPattern(tile, 'repeat');
}
