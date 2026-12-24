import { useEffect, useRef, useState } from 'react';
import { useLocation } from 'react-router';
import { reloadForUpdate } from '../reload';
import styles from './UpdateNotice.module.css';
import { countAnswers, useNewVersion } from './version';

/** Always shows what is present, so nothing is lost when the page is loaded again. May hang on a wall for weeks. */
const PRESENT = /^\/sites\/\d+$/;
/**
 * This and 「履歴」 only show something, and which period that is follows from the address. Elsewhere, something may
 * have been typed or issued.
 */
const ONLY_SHOWS = /^\/sites\/\d+(\/history(\/.*)?)?$/;

/**
 * So long after the last touch, nobody is reading any more. Loading the page again takes away the place on it, the
 * part of a chart that is shown, and the focus. There is no hurry: the old page still works for the most part.
 */
const QUIET_MS = 5 * 60_000;
/** Screen readers move the focus, and scroll, often without anything else that could be noticed here. */
const TOUCHES = [
  'pointerdown',
  'pointermove',
  'keydown',
  'wheel',
  'touchmove',
  'scroll',
  'focusin',
];
/** After the server could not be reached. */
const RETRY_MS = 10_000;
/**
 * So often the server may answer other questions but give no page, before the user is told. Something between them
 * is wrong then, and waiting does not help. During an outage there are no answers, and nothing to tell.
 */
const MOST_FAILURES = 3;

/**
 * How much of the height the notice may take at the bottom. With large text on a small screen it would leave
 * no room between the bars for what the user is told to finish.
 */
const LARGEST_SHARE = 0.4;
/** Below the notice on a large screen, and a little between it and what has the focus. */
const GAP = 40;

/**
 * Replaces the page after an update of the server: by itself where that disturbs nobody, and otherwise the
 * user is told and decides.
 */
export function UpdateNotice() {
  const version = useNewVersion();
  const { pathname } = useLocation();
  /** Not by the clock, which can be put back. */
  const lastTouch = useRef(0);
  /** The screen that was shown when the update was noticed. */
  const noticedOn = useRef<string | null>(null);
  /** Failures between which the server has answered, and its answers up to the last failure. */
  const failures = useRef({ count: 0, answers: 0 });
  /** It has just been tried and the same page has come again, or there is no page to be had. */
  const [hasFailed, setFailed] = useState(false);
  /** Of which version the user does not want to hear any more. */
  const [closed, setClosed] = useState<string | null>(null);
  const isOutdated = version !== null;
  const isPresent = PRESENT.test(pathname);
  const onlyShows = ONLY_SHOWS.test(pathname);

  useEffect(() => {
    const touch = () => {
      lastTouch.current = performance.now();
    };
    touch();
    for (const name of TOUCHES) window.addEventListener(name, touch, { passive: true });
    return () => {
      for (const name of TOUCHES) window.removeEventListener(name, touch);
    };
  }, []);

  useEffect(() => {
    if (!isOutdated) {
      noticedOn.current = null;
      failures.current.count = 0;
      setFailed(false);
      return;
    }
    noticedOn.current ??= pathname;
    if (!onlyShows) return;
    let isHere = true;
    let isTrying = false;
    let lastTry = Number.NEGATIVE_INFINITY;
    const update = async (isWanted: () => boolean) => {
      if (isTrying || performance.now() - lastTry < RETRY_MS) return;
      isTrying = true;
      const outcome = await reloadForUpdate(() => isHere && isWanted());
      isTrying = false;
      lastTry = performance.now();
      if (!isHere) return;
      const last = failures.current;
      const answers = countAnswers();
      if (outcome !== 'no page') last.count = 0;
      else if (answers !== last.answers) last.count++;
      last.answers = answers;
      setFailed(outcome === 'useless' || last.count >= MOST_FAILURES);
    };
    // The user has just changed the screen, and expects something new anyway.
    if (noticedOn.current !== pathname) {
      noticedOn.current = pathname;
      void update(() => true);
    }
    const isUnused = () =>
      document.querySelector('dialog[open]') === null &&
      performance.now() - lastTouch.current > QUIET_MS;
    const timer = setInterval(() => {
      if (isPresent && isUnused()) void update(isUnused);
    }, 1000);
    return () => {
      isHere = false;
      clearInterval(timer);
    };
  }, [isOutdated, isPresent, onlyShows, pathname]);

  const isShown = isOutdated && version !== closed && (!isPresent || hasFailed);
  const notice = useRef<HTMLDivElement>(null);
  /** It is then only at the end of the page, where it covers nothing. */
  const [isLarge, setLarge] = useState(false);
  useEffect(() => {
    if (!isShown || !notice.current) return;
    const element = notice.current;
    const { style } = document.documentElement;
    const measure = () => {
      const isLarge = element.offsetHeight > window.innerHeight * LARGEST_SHARE;
      setLarge(isLarge);
      // For what gets the focus, see base.css.
      style.setProperty('--notice', isLarge ? '0px' : `${element.offsetHeight + GAP}px`);
      return !isLarge;
    };
    if (measure()) uncoverFocus(element);
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    window.addEventListener('resize', measure);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', measure);
      style.removeProperty('--notice');
    };
  }, [isShown]);

  const close = () => {
    // The button disappears, and the browser would let go of the focus.
    document.querySelector<HTMLElement>('h1')?.focus({ preventScroll: true });
    setClosed(version);
  };

  return (
    // Always there, because screen readers only notice changes inside of it.
    <div role="status" className={isLarge ? undefined : styles.place}>
      {isShown && (
        <div ref={notice} className={styles.notice}>
          <p>
            新しいバージョンがあります。
            {onlyShows
              ? '再読み込みして更新してください。'
              : '再読み込みすると、入力中の内容や、発行した認証情報とリンクの表示は消えます。作業を終えてから再読み込みしてください。'}
          </p>
          <div className={styles.buttons}>
            <button
              type="button"
              className={styles.button}
              onClick={() => window.location.reload()}
            >
              再読み込み
            </button>
            <button type="button" className={styles.button} onClick={close}>
              閉じる
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

/** Whoever is typing when the notice comes must go on seeing where. Nothing moves if it is not covered. */
function uncoverFocus(notice: HTMLElement) {
  const focused = document.activeElement;
  if (!focused?.matches('input, select, textarea, button, a, summary')) return;
  const [field, cover] = [focused.getBoundingClientRect(), notice.getBoundingClientRect()];
  if (field.bottom > cover.top && field.top < cover.bottom) {
    focused.scrollIntoView({ block: 'nearest' });
  }
}
