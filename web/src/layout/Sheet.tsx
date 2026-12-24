import { type MouseEvent, type ReactNode, useEffect, useId, useRef } from 'react';
import styles from './Sheet.module.css';

interface Props {
  title: string;
  /** Name of the button for screen readers, if its content does not say enough. */
  buttonLabel?: string | undefined;
  button: ReactNode;
  /** For a button that does not look like one of the bar. */
  buttonClassName?: string | undefined;
  /** Gets a function that closes the sheet. */
  children: (close: () => void) => ReactNode;
}

/**
 * A button that opens a sheet at the bottom of the screen, where a thumb reaches it.
 *
 * It is a modal `<dialog>`: the browser keeps the focus inside, closes it with Escape or the back
 * gesture, and gives the focus back to the button.
 */
export function Sheet({ title, buttonLabel, button, buttonClassName, children }: Props) {
  const opener = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const close = () => dialog.current?.close();
  useEffect(() => {
    // When a tablet is turned, CSS can hide the button and the sheet with it. An open one would
    // then be invisible, but still keep the user from everything else.
    const closeIfHidden = () => {
      if (opener.current?.getClientRects().length === 0) dialog.current?.close();
    };
    window.addEventListener('resize', closeIfHidden);
    return () => window.removeEventListener('resize', closeIfHidden);
  }, []);
  const closeOutside = (event: MouseEvent) => {
    // The content covers all of the dialog, so only its backdrop is left.
    if (event.target === dialog.current) close();
  };
  return (
    <>
      <button
        ref={opener}
        type="button"
        className={buttonClassName ?? styles.button}
        aria-haspopup="dialog"
        aria-label={buttonLabel}
        onClick={() => dialog.current?.showModal()}
      >
        {button}
      </button>
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: Escape already closes a dialog */}
      <dialog
        ref={dialog}
        className={styles.dialog}
        aria-labelledby={titleId}
        onClick={closeOutside}
      >
        <div className={styles.content}>
          <h2 id={titleId} className={styles.title}>
            {title}
          </h2>
          {children(close)}
          <button type="button" className={styles.close} onClick={close}>
            閉じる
          </button>
        </div>
      </dialog>
    </>
  );
}
