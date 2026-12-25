import { useEffect, useRef } from 'react';
import { useFullView } from '../layout/fullView';
import { FullIcon, MenuIcon } from '../layout/icons';
import ui from '../ui/ui.module.css';
import styles from './FullViewButtons.module.css';
import { useRoomAlone } from './layout';

/** Shows 「現在」 without the menu on all of the screen, and leads back. */
export function FullViewButtons() {
  const { isFull, isFullscreen, open, close } = useFullView();
  const { inWindow, onScreen } = useRoomAlone();
  const place = useRef<HTMLDivElement>(null);
  /** One of them was pressed, and may take the focus with it when it goes. */
  const isPressed = useRef(false);
  const canFill = document.fullscreenEnabled === true;
  const isOffered = isFull ? canFill && !isFullscreen : inWindow || (canFill && onScreen);

  // biome-ignore lint/correctness/useExhaustiveDependencies: these say which of them are there
  useEffect(() => {
    if (!isPressed.current || document.activeElement !== document.body) return;
    place.current?.querySelector('button')?.focus();
  }, [isFull, isOffered]);

  const run = (action: () => void) => () => {
    isPressed.current = true;
    action();
  };
  if (!isFull && !isOffered) return null;
  return (
    <div ref={place} className={styles.buttons}>
      {isOffered && (
        <button type="button" className={ui.button} onClick={run(open)}>
          <FullIcon />
          全画面で表示
        </button>
      )}
      {isFull && (
        <button type="button" className={ui.button} onClick={run(close)}>
          <MenuIcon />
          {isFullscreen ? '全画面表示を終了' : 'メニューを表示'}
        </button>
      )}
    </div>
  );
}
