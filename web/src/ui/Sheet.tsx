import {
  type MouseEvent,
  type ReactNode,
  type Ref,
  useEffect,
  useId,
  useImperativeHandle,
  useRef,
} from 'react';
import styles from './Sheet.module.css';
import ui from './ui.module.css';

export interface DialogHandle {
  readonly open: () => void;
}

interface DialogProps {
  title: string;
  /**
   * Whether it asks something that has to be read first. The focus is then on the title, and not on the
   * first button, which would be the one that cannot be undone.
   */
  isQuestion?: boolean | undefined;
  onToggle?: ((isOpen: boolean) => void) | undefined;
  /** Gets a function that closes the sheet. */
  children: (close: () => void) => ReactNode;
}

interface Props extends DialogProps {
  /** Name of the button for screen readers, if its content does not say enough. */
  buttonLabel?: string | undefined;
  button: ReactNode;
  /** For a button that does not look like one of the bar. */
  buttonClassName?: string | undefined;
}

/** A button that opens a {@link Dialog}. */
export function Sheet({ buttonLabel, button, buttonClassName, ...rest }: Props) {
  const dialog = useRef<DialogHandle>(null);
  return (
    <>
      <button
        type="button"
        className={buttonClassName ?? styles.button}
        aria-haspopup="dialog"
        aria-label={buttonLabel}
        onClick={() => dialog.current?.open()}
      >
        {button}
      </button>
      <Dialog ref={dialog} {...rest} />
    </>
  );
}

/**
 * A sheet at the bottom of the screen, where a thumb reaches it.
 *
 * It is a modal `<dialog>`: the browser keeps the focus inside, closes it with Escape or the back
 * gesture, and gives the focus back to what opened it.
 */
export function Dialog(props: DialogProps & { ref: Ref<DialogHandle> }) {
  const { ref, title, isQuestion, onToggle, children } = props;
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const titleId = useId();
  /** Whether a press beside the dialog has closed something in it. */
  const isDone = useRef(false);
  useImperativeHandle(ref, () => ({
    open: () => {
      dialog.current?.showModal();
      onToggle?.(true);
      // This also scrolls back if the browser has gone to a button further down.
      if (isQuestion) heading.current?.focus();
      // For what does not begin with its first button.
      else dialog.current?.querySelector<HTMLElement>('[data-start]')?.focus();
    },
  }));
  const close = () => {
    dialog.current?.close();
    // The event comes a moment later.
    onToggle?.(false);
  };
  useEffect(() => {
    // When a tablet is turned, CSS can hide the place where the sheet is. An open one would then be
    // invisible, but still keep the user from everything else.
    const closeIfHidden = () => {
      if (dialog.current?.getClientRects().length === 0) dialog.current?.close();
    };
    window.addEventListener('resize', closeIfHidden);
    return () => window.removeEventListener('resize', closeIfHidden);
  }, []);
  const closeOutside = (event: MouseEvent) => {
    // The content covers all of the dialog, so only its backdrop is left.
    if (event.target === dialog.current && !isDone.current) close();
  };
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: Escape already closes a dialog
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
        <button type="button" className={`${ui.action} ${styles.close}`} onClick={close}>
          閉じる
        </button>
      </div>
    </dialog>
  );
}
