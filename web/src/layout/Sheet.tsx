import { type MouseEvent, type ReactNode, useEffect, useId, useRef } from 'react';
import styles from './Sheet.module.css';

interface Props {
  title: string;
  /** Name of the button for screen readers, if its content does not say enough. */
  buttonLabel?: string | undefined;
  button: ReactNode;
  /** For a button that does not look like one of the bar. */
  buttonClassName?: string | undefined;
  /**
   * Whether it asks something that has to be read first. The focus is then on the title, and not on the
   * first button, which would be the one that cannot be undone.
   */
  isQuestion?: boolean;
  onToggle?: (isOpen: boolean) => void;
  /** Gets a function that closes the sheet. */
  children: (close: () => void) => ReactNode;
}

/**
 * A button that opens a sheet at the bottom of the screen, where a thumb reaches it.
 *
 * It is a modal `<dialog>`: the browser keeps the focus inside, closes it with Escape or the back
 * gesture, and gives the focus back to the button.
 */
export function Sheet(props: Props) {
  const { title, buttonLabel, button, buttonClassName, isQuestion, onToggle, children } = props;
  const opener = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const titleId = useId();
  /** Whether a press beside the dialog has closed something in it. */
  const isDone = useRef(false);
  const open = () => {
    dialog.current?.showModal();
    onToggle?.(true);
    // This also scrolls back if the browser has gone to a button further down.
    if (isQuestion) heading.current?.focus();
    // For what does not begin with its first button.
    else dialog.current?.querySelector<HTMLElement>('[data-start]')?.focus();
  };
  const close = () => {
    dialog.current?.close();
    // The event comes a moment later.
    onToggle?.(false);
  };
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
    if (event.target === dialog.current && !isDone.current) close();
  };
  return (
    <>
      <button
        ref={opener}
        type="button"
        className={buttonClassName ?? styles.button}
        aria-haspopup="dialog"
        aria-label={buttonLabel}
        onClick={open}
      >
        {button}
      </button>
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: Escape already closes a dialog */}
      <dialog
        ref={dialog}
        className={styles.dialog}
        aria-labelledby={titleId}
        onPointerDown={(event) => {
          isDone.current = event.defaultPrevented;
        }}
        onClick={closeOutside}
        onClose={() => onToggle?.(false)}
      >
        <div className={styles.content} data-question={isQuestion}>
          <h2
            ref={heading}
            id={titleId}
            tabIndex={isQuestion ? -1 : undefined}
            className={styles.title}
          >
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
