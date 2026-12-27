import { type Point, round } from './places';

/**
 * A bulge of a cloud: the middle and the radius of a circle, and how round the notch to the next one is. In units of
 * its shape, from the lower edge up, so what is up is negative.
 */
export type Bulge = readonly [x: number, y: number, radius: number, notch?: number];

const NOTCH = 5;

/** The arc between two bulges: of a circle that touches both from outside, on the left of the way to the second one. */
function notchOf([ax, ay, a, notch = NOTCH]: Bulge, [bx, by, b]: Bulge) {
  const [p, q] = [a + notch, b + notch];
  const [dx, dy] = [bx - ax, by - ay];
  const far = Math.hypot(dx, dy);
  const ahead = (p * p - q * q + far * far) / (2 * far);
  const aside = Math.sqrt(Math.max(p * p - ahead * ahead, 0));
  const x = ax + (dx * ahead + dy * aside) / far;
  const y = ay + (dy * ahead - dx * aside) / far;
  return {
    notch,
    end: { x: ax + ((x - ax) * a) / p, y: ay + ((y - ay) * a) / p },
    next: { x: bx + ((x - bx) * b) / q, y: by + ((y - by) * b) / q },
  };
}

const at = ({ x, y }: Point) => `${round(x)} ${round(y)}`;

/** Along a bulge, clockwise. */
function along([x, y, radius]: Bulge, from: Point, to: Point) {
  const turn = Math.atan2(to.y - y, to.x - x) - Math.atan2(from.y - y, from.x - x);
  const isLong = (turn + 4 * Math.PI) % (2 * Math.PI) > Math.PI;
  return `A${radius} ${radius} 0 ${isLong ? 1 : 0} 1 ${at(to)}`;
}

/** Around bulges that go clockwise around a cloud. Those below it are large, so that its lower edge is nearly flat. */
export function outlineOf(bulges: readonly Bulge[]): string {
  const notches = bulges.map((bulge, index) =>
    notchOf(bulge, bulges[(index + 1) % bulges.length] as Bulge),
  );
  const last = notches.at(-1);
  if (!last) return '';
  let from = last.next;
  let path = `M${at(from)}`;
  bulges.forEach((bulge, index) => {
    const { notch, end, next } = notches[index] as ReturnType<typeof notchOf>;
    path += `${along(bulge, from, end)}A${notch} ${notch} 0 0 0 ${at(next)}`;
    from = next;
  });
  return `${path}z`;
}

/** Over bulges from the left to the right, and far below them. */
export function ridgeOf(bulges: readonly Bulge[]): string {
  const [first, last] = [bulges[0], bulges.at(-1)];
  if (!first || !last) return '';
  let from = { x: first[0] - first[2], y: first[1] };
  let path = `M${round(from.x)} 20V${round(from.y)}`;
  bulges.forEach((bulge, index) => {
    const following = bulges[index + 1];
    if (!following) {
      path += along(bulge, from, { x: bulge[0] + bulge[2], y: bulge[1] });
      return;
    }
    const { notch, end, next } = notchOf(bulge, following);
    path += `${along(bulge, from, end)}A${notch} ${notch} 0 0 0 ${at(next)}`;
    from = next;
  });
  return `${path}V20z`;
}
