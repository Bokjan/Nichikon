import { type KeyboardEvent, lazy, type ReactNode, Suspense, useRef, useState } from 'react';
import { leftAt, partAt, widthOf } from './geometry';
import styles from './HeatMap.module.css';
import { Overlay, type Side, Surface, sideOf } from './Surface';
import { type Shaded, useShades } from './shades';
import { usePosition } from './usePosition';
import { useReading } from './useReading';

const HeatCanvas = lazy(() => import('./HeatCanvas'));

/** In rem. */
const HEIGHT = 15;
const LEFT = 2.5;

/** Something that is written below the columns. */
export interface ColumnLabel {
  /** From which column on, and up to which one: it is in the middle. */
  readonly from: number;
  readonly to: number;
  readonly text: string;
  /** On a line of its own. Either all of them have one or none. */
  readonly below?: string;
}

interface Props {
  /** What the axis stands for. What was selected is gone with it. */
  axis: string;
  place: Shaded;
  /** Column by column from the top down. See `HeatCanvas`. The same object as long as nothing changes. */
  cells: Int8Array;
  rows: number;
  hatched: number;
  /** The first and the last cell of which something can be known. */
  first: number;
  last: number;
  /** What is written beside some of the rows, at their start. */
  rowLabels: readonly { readonly at: number; readonly text: string }[];
  columnLabels: readonly ColumnLabel[];
  /** How many columns a large step has. */
  page: number;
  label: string;
  help: string;
  /** What is at a cell, in words. */
  describe: (cell: number) => string;
  /** The same to look at. `isHeld` says that it stays there. Then, `move` leads to a column beside it. */
  readout: (cell: number, isHeld: boolean, move: (columns: number) => void) => ReactNode;
  /** Goes to what is behind a cell. */
  open: (cell: number) => void;
}

/**
 * Many values as steps of colour, in columns and rows, with one position in both directions at which they are read.
 * It works like bars: a click leads to what is behind, and after a finger, the values stay with a link.
 */
export function HeatMap(props: Props) {
  const { axis, place, cells, rows, hatched, first, last, rowLabels, columnLabels, page } = props;
  const { label, help, describe, readout, open } = props;
  const surface = useRef<HTMLDivElement>(null);
  const shades = useShades(place);
  const count = cells.length;
  const columns = count / rows;
  // Cells are counted down each column and then in the next one, so a cell is a place on a single axis.
  const position = usePosition({
    ...{ key: axis, surface, view: { from: 0, to: count }, step: 1, first, last, isSpan: true },
  });
  const { selected, said, nearest, select } = position;
  const locate = (x: number, y: number) => {
    const box = surface.current?.getBoundingClientRect() ?? { top: 0, height: 1 };
    const column = partAt(surface.current, x, LEFT) * columns;
    const row = Math.floor(((y - box.top) / box.height) * rows);
    // Beside the columns, there is nothing. Above and below them, the nearest row is meant.
    return Math.floor(column) * rows + Math.min(Math.max(row, 0), rows - 1);
  };
  const reading = useReading({
    ...{ key: axis, surface, position, count, left: LEFT, open, locate },
    canOpen: (cell) => first <= cell && cell <= last,
  });
  const { isHeld, leads, drop, handlers } = reading;

  /** The same row of another column, as far as there is one. */
  const beside = (cell: number, by: number) => {
    const [from, to] = [first, last].map((end) => Math.floor(end / rows)) as [number, number];
    const column = Math.min(Math.max(Math.floor(cell / rows) + by, from), to);
    return column * rows + (cell % rows);
  };
  const press = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const next = {
      ArrowLeft: beside(said, -1),
      ArrowRight: beside(said, 1),
      ArrowUp: said - 1,
      ArrowDown: said + 1,
      PageUp: beside(said, -page),
      PageDown: beside(said, page),
      Home: first,
      End: last,
    }[event.key];
    if (event.key === 'Escape') drop();
    else if (event.key === 'Enter') open(said);
    else if (next !== undefined) select(nearest(next));
    else return;
    // The page would scroll as well.
    if (event.key !== 'Escape') event.preventDefault();
  };

  const column = Math.floor((selected ?? 0) / rows);
  /** Where the values were when a finger began to go on by a column: the buttons must not run away from it. */
  const [kept, setKept] = useState<{ side: Side; held: number } | null>(null);
  const move = (by: number) => {
    if (selected === null) return;
    const next = nearest(beside(selected, by));
    setKept({ side: side ?? sideOf((column + 0.5) / columns), held: next });
    select(next);
  };
  const side = kept?.held === selected ? kept.side : null;
  const overlay = selected !== null && (
    <Overlay
      start={column / columns}
      end={(column + 1) / columns}
      left={LEFT}
      side={side}
      row={{ top: `${(HEIGHT * (selected % rows)) / rows}rem`, height: `${HEIGHT / rows}rem` }}
    >
      {readout(selected, isHeld, move)}
    </Overlay>
  );
  return (
    <div>
      <Surface
        {...{ surface, label, help, overlay }}
        range={{ min: first, max: last, now: said }}
        text={describe(said)}
        handlers={{ ...handlers, onKeyDown: press, onFocus: position.hold }}
        opens
        leads={leads}
      >
        <div className={styles.map} style={{ height: `${HEIGHT}rem` }}>
          {rowLabels.map(({ at, text }) => (
            <span
              key={at}
              className={at === rows ? `${styles.row} ${styles.end}` : styles.row}
              style={{ top: `${(100 * at) / rows}%`, width: `${LEFT - 0.375}rem` }}
              aria-hidden="true"
            >
              {text}
            </span>
          ))}
          <div className={styles.cells} style={{ left: leftAt(0, LEFT), width: widthOf(1, LEFT) }}>
            <Suspense>
              <HeatCanvas {...{ cells, rows, shades, hatched }} />
            </Suspense>
          </div>
        </div>
      </Surface>
      <div
        className={styles.columns}
        data-double={columnLabels.some(({ below }) => below !== undefined) || undefined}
        aria-hidden="true"
      >
        {columnLabels.map(({ from, to, text, below }) => (
          <span
            key={from}
            style={{
              left: leftAt(from / columns, LEFT),
              width: widthOf((to - from) / columns, LEFT),
            }}
          >
            {text}
            {below !== undefined && <span>{below}</span>}
          </span>
        ))}
      </div>
    </div>
  );
}
