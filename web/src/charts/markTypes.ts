import type { Span } from './span';

/** Something that lies behind the lines or bars, in all charts below each other. In the unit of the axis. */
export interface Mark extends Span {
  /**
   * - `missing`: nothing is known. The same hatch wherever that is so.
   * - `tint`: something was different from usual. What that was is written in a lane.
   * - `change`: a line where something became another one, at `from`.
   */
  readonly look: 'missing' | 'tint' | 'change';
  /** Only in the first chart, which has what it is about. */
  readonly isInFirst?: boolean;
}

/** A row of its own below the charts, for one sort of thing. Its name says what it is, and not its colour. */
export interface Lane {
  readonly name: string;
  readonly items: readonly LaneItem[];
}

export interface LaneItem extends Span {
  /** A low or a high block, or a box with a text for as much as there is room for that. */
  readonly look: 'low' | 'high' | 'part';
  readonly text?: string;
}

/** Closer than this share of what is visible, nobody could see that there are two. */
const CLOSE = 1 / 300;

/**
 * What is visible of these, in the order of the axis, whatever theirs is. Those that nearly touch each other
 * are one: a cloud can end and begin something a hundred times a day.
 */
export function visibleOf<T extends Span & { readonly look: string; readonly text?: string }>(
  items: readonly T[],
  view: Span,
): T[] {
  const close = (view.to - view.from) * CLOSE;
  const shown: T[] = [];
  for (const item of [...items].sort((a, b) => a.from - b.from)) {
    if (item.to < view.from || item.from > view.to) continue;
    const last = shown.at(-1);
    const isSame = last?.look === item.look && last.text === item.text && item.look !== 'change';
    if (last && isSame && item.from - last.to < close) {
      shown[shown.length - 1] = { ...last, to: Math.max(last.to, item.to) };
    } else shown.push(item);
  }
  return shown;
}
