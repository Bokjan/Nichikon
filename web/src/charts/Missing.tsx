import { leftAt, widthOf } from './geometry';
import styles from './Missing.module.css';

interface Props {
  /** From where to where, as parts of the axis from 0 to 1. */
  from: number;
  to: number;
  left: number;
  /** For the style sheets, from the top and the bottom of the chart. */
  top: string;
  bottom: string;
}

/** Hatching where nothing is known, which is something else than 0. */
export function Missing({ from, to, left, top, bottom }: Props) {
  return (
    <span
      className={styles.missing}
      style={{ left: leftAt(from, left), width: widthOf(to - from, left), top, bottom }}
    />
  );
}
