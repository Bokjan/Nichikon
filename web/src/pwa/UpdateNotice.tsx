import { useEffect, useRef, useState } from 'react';
import { useLocation } from 'react-router';
import { reloadForUpdate } from '../reload';
import styles from './UpdateNotice.module.css';
import { useIsOutdated } from './version';

/**
 * 「現在」 and 「履歴」 only show something, and what they show follows from the address. So loading the page
 * again takes nothing from the user there. Elsewhere, something may have been typed or issued.
 */
const ONLY_SHOWS = /^\/sites\/\d+(\/history(\/.*)?)?$/;

/** Nobody is in the middle of something if nothing has been touched for this long. */
const QUIET_MS = 10_000;
const TOUCHES = ['pointerdown', 'pointermove', 'keydown', 'wheel', 'touchmove'];

/**
 * Replaces the page after an update of the server: by itself where that disturbs nobody, and otherwise the
 * user is told and decides.
 */
export function UpdateNotice() {
  const isOutdated = useIsOutdated();
  const { pathname } = useLocation();
  const lastTouch = useRef(Number.NEGATIVE_INFINITY);
  /** The screen that was shown when the update was noticed. */
  const noticedOn = useRef<string | null>(null);
  /** It has just been tried, and the same page has come again. */
  const [hasFailed, setFailed] = useState(false);
  const onlyShows = ONLY_SHOWS.test(pathname);

  useEffect(() => {
    const touch = () => {
      lastTouch.current = Date.now();
    };
    for (const name of TOUCHES) window.addEventListener(name, touch, { passive: true });
    return () => {
      for (const name of TOUCHES) window.removeEventListener(name, touch);
    };
  }, []);

  useEffect(() => {
    if (!isOutdated) {
      noticedOn.current = null;
      setFailed(false);
      return;
    }
    noticedOn.current ??= pathname;
    if (!onlyShows) return;
    const update = () => setFailed(!reloadForUpdate());
    // The user has just changed the screen, and expects something new anyway.
    if (noticedOn.current !== pathname) {
      noticedOn.current = pathname;
      update();
    }
    const timer = setInterval(() => {
      const isQuiet = Date.now() - lastTouch.current > QUIET_MS;
      if (isQuiet && document.querySelector('dialog[open]') === null) update();
    }, 1000);
    return () => clearInterval(timer);
  }, [isOutdated, onlyShows, pathname]);

  const isShown = isOutdated && (!onlyShows || hasFailed);
  return (
    // Always there, because screen readers only notice changes inside of it.
    <div role="status" className={styles.place}>
      {isShown && (
        <div className={styles.notice}>
          <p>
            サーバーが更新されました。
            {onlyShows
              ? '新しい画面にするには、再読み込みしてください。'
              : '入力した内容や、発行した認証情報とリンクは消えるため、済んでから再読み込みしてください。'}
          </p>
          <button type="button" className={styles.button} onClick={() => window.location.reload()}>
            再読み込み
          </button>
        </div>
      )}
    </div>
  );
}
