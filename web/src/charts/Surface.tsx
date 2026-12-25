import {
  type ComponentProps,
  type CSSProperties,
  type ReactNode,
  type RefObject,
  useId,
} from 'react';
import { leftAt, PLOT, visiblePart, widthOf } from './geometry';
import styles from './Surface.module.css';

interface Props {
  surface: RefObject<HTMLDivElement | null>;
  /** What can be selected here, for screen readers. */
  label: string;
  /** Which keys do what. */
  help: string;
  /** The limits of what can be selected, and what is. */
  range: { readonly min: number; readonly max: number; readonly now: number };
  /** What is there, in words. */
  text: string;
  /** What the mouse, fingers, and keys do. */
  handlers: ComponentProps<'div'>;
  /**
   * Whether there is something behind the places, to which a click leads. If not, the mouse marks what to zoom
   * into. `leads` says whether that is so where the mouse is.
   */
  opens?: boolean;
  leads?: boolean;
  /** Whether the charts take all of the height of what they are in, which has to be a column of a flexbox. */
  isFilling?: boolean | undefined;
  /** A {@link Cursor} at what is selected. Behind the charts, so that their legends cover it. */
  cursor?: ReactNode;
  /** What is written beside it. */
  overlay: ReactNode;
  /** The charts. */
  children: ReactNode;
}

/**
 * Lies over charts with the same axis, and is where their values are read. For screen readers and the
 * keyboard, it is a slider.
 *
 * ECharts has something like it, but only for a single chart and not for the keyboard, and on a
 * phone it stays when the finger begins to scroll the page. Its tooltips also need `style`
 * attributes, which the Content-Security-Policy does not allow.
 */
export function Surface(props: Props) {
  const { surface, label, help, range, text, handlers, opens, leads, overlay, children } = props;
  const { isFilling, cursor } = props;
  const helpId = useId();
  return (
    <div className={styles.charts} data-filling={isFilling || undefined}>
      {cursor}
      {children}
      <div
        ref={surface}
        className={styles.surface}
        data-opens={opens || undefined}
        data-leads={leads || undefined}
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-describedby={helpId}
        aria-valuemin={range.min}
        aria-valuemax={range.max}
        aria-valuenow={range.now}
        aria-valuetext={text}
        {...handlers}
      />
      <p id={helpId} hidden>
        {help}
      </p>
      {overlay}
    </div>
  );
}

export type Side = 'left' | 'right';

interface Marked {
  /** Which part of the plots is marked, from 0 to 1. A line if both are the same. */
  start: number;
  end: number;
  /** Room for the numbers beside the charts, in rem. */
  left?: number;
  kind?: 'selection' | 'short' | undefined;
}

interface CursorProps extends Marked {
  /** Room below the last chart, in rem, where the mark does not go. */
  bottom: number;
}

/** Marks a place in all of the charts below each other, but not in the legends between them. */
export function Cursor({ start, end, bottom, left = PLOT.left, kind }: CursorProps) {
  const { from, width } = visiblePart(start, end);
  return (
    <div
      className={styles.cursor}
      style={{ left: leftAt(from, left), width: widthOf(width, left), bottom: `${bottom}rem` }}
      data-kind={kind}
      aria-hidden="true"
    />
  );
}

interface OverlayProps extends Marked {
  /** If only a cell between the top and the bottom is marked: where it is there, for the style sheets. */
  row?: { readonly top: string; readonly height: string };
  /** On which side it is written, if not where there is more room. */
  side?: Side | null;
  /**
   * What the surface does with a finger, if this stays there: a finger on it means the charts behind it, and not
   * the key of a legend that nobody can see. Without it, everything goes through.
   */
  held?: ComponentProps<'div'> | undefined;
  /** What is written beside it. */
  children: ReactNode;
}

/** Where there is more room beside a place, from 0 to 1. */
export const sideOf = (place: number): Side => (place > 0.5 ? 'left' : 'right');

export function Overlay({
  start,
  end,
  left = PLOT.left,
  kind,
  row,
  side,
  held,
  children,
}: OverlayProps) {
  // An average can have begun before what is visible.
  const { from, width } = visiblePart(start, end);
  const middle = from + width / 2;
  const isLate = side ? side === 'left' : sideOf(middle) === 'left';
  // Beside the mark, and not over it. What the mouse marks can be too wide for that.
  const at = kind ? middle : isLate ? from : from + width;
  return (
    <div
      className={styles.overlay}
      style={{ '--at': leftAt(at, left) } as CSSProperties}
      data-side={isLate ? 'left' : 'right'}
      aria-hidden="true"
    >
      {row && (
        <div
          className={styles.cursor}
          style={{ left: leftAt(from, left), width: widthOf(width, left), ...row }}
          data-kind="cell"
        />
      )}
      {children && (
        <div className={styles.readout}>
          {children}
          {held && <div className={styles.cover} {...held} />}
        </div>
      )}
    </div>
  );
}
