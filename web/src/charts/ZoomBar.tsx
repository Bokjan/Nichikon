import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { withUnit } from '../format';
import ui from '../ui/ui.module.css';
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
  const { span, settled, hasChanged, charts } = zoom;
  const button = useRef<HTMLButtonElement>(null);
  const isZoomed = span !== null;
  useLayoutEffect(() => {
    // The button has just disappeared, whatever has ended the zoom. The browser would let go of the focus.
    if (!isZoomed && document.activeElement === button.current) {
      charts.current?.focus({ preventScroll: true });
    }
  }, [isZoomed, charts]);
  const news = settled ? `${spanText(settled)}を拡大` : hasChanged ? '全体を表示' : '';
  return (
    <div className={styles.bar}>
      <p className={ui.hidden} role="status">
        {useLater(news, zoom.isMoving ? null : ANNOUNCE_MS)}
      </p>
      <p className={styles.hint} data-hidden={isZoomed || !isOn || undefined}>
        <span className={styles.mouse}>横にドラッグして拡大</span>
        <span className={styles.touch}>
          {withUnit(2, '本指')}で拡大。拡大中は{withUnit(1, '本指')}で移動、長押しで値
        </span>
      </p>
      <p className={styles.zoomed} data-hidden={!isZoomed || !isOn || undefined}>
        <span className={styles.span} data-longest={longest}>
          <span>{span && spanText(span)}</span>
        </span>
        <button
          ref={button}
          type="button"
          className={styles.reset}
          onClick={() => zoom.settle(null)}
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
