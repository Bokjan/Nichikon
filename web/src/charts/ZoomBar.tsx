import { useEffect, useState } from 'react';
import type { Span } from './span';
import type { Zoom } from './useZoom';
import styles from './ZoomBar.module.css';

interface Props {
  zoom: Zoom;
  spanText: (span: Span) => string;
  /** The longest that this can say, to keep the room for it. */
  longest: string;
  /** Without charts, there is nothing to zoom. The room stays. */
  isOn: boolean;
}

/** So long after a change, it is announced. Of several quick ones, only the last is worth it. */
export const ANNOUNCE_MS = 500;

/**
 * Which part of the charts is visible, and the way back. As long as that is all, how to change it.
 *
 * It always takes the same room: the charts below it must not move while two fingers are on them.
 */
export function ZoomBar({ zoom, spanText, longest, isOn }: Props) {
  const { span, settled, hasChanged } = zoom;
  const news = settled ? `${spanText(settled)}を拡大` : hasChanged ? '全体を表示' : '';
  return (
    <div className={styles.bar}>
      <p className={styles.said} role="status">
        {useLater(news, zoom.isMoving ? null : ANNOUNCE_MS)}
      </p>
      <p className={styles.hint} data-hidden={span !== null || !isOn || undefined}>
        <span className={styles.mouse}>横にドラッグして拡大</span>
        <span className={styles.touch}>2 本指で拡大、拡大中は長押しで値を表示</span>
      </p>
      <p className={styles.zoomed} data-hidden={span === null || !isOn || undefined}>
        <span className={styles.span} data-longest={longest}>
          <span>{span && spanText(span)}</span>
        </span>
        <button
          type="button"
          className={styles.reset}
          onClick={({ currentTarget }) => {
            zoom.settle(null);
            // The button disappears, and the focus with it. The charts are next to it.
            const charts = currentTarget.closest('section')?.querySelector('[role=slider]');
            (charts as HTMLElement | null | undefined)?.focus({ preventScroll: true });
          }}
        >
          元に戻す
        </button>
      </p>
    </div>
  );
}

/**
 * A text once it has stayed the same for a while. As long as that is `null`, the one before stays. None is
 * said at once, since nobody hears it.
 */
function useLater(text: string, delay: number | null): string {
  const [said, setSaid] = useState(text);
  useEffect(() => {
    if (delay === null) return;
    const timer = setTimeout(() => setSaid(text), delay);
    return () => clearTimeout(timer);
  }, [text, delay]);
  return text === '' ? '' : said;
}
