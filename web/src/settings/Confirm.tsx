import { type ReactNode, useEffect, useRef } from 'react';
import { messageFor } from '../api/messages';
import { Sheet } from '../layout/Sheet';
import page from '../pages/AccountPage.module.css';
import styles from './Settings.module.css';
import { useAction } from './useAction';

interface Props {
  title: string;
  /** Of the button that opens it. */
  button: string;
  /** If that does not say which one. */
  buttonLabel?: string;
  /** Of the button that does it, also while it is working. */
  labels: readonly [string, string];
  /** What will happen. */
  children: ReactNode;
  /** Why it cannot be done right now. */
  obstacle?: string | null;
  /** Throws if it fails. */
  run: () => Promise<void>;
  /** Once it is done and the question has gone. */
  onDone: () => void;
  /**
   * If the button goes away while the question is open: somebody else has done it, or it was done although
   * the answer was lost. The question would be gone without a word.
   */
  onVanish: () => void;
}

/** A button for something that cannot be undone. It asks first, and says what will happen. */
export function Confirm(props: Props) {
  const { title, button, buttonLabel, labels, children, obstacle, run } = props;
  const action = useAction();
  const isOpen = useRef(false);
  const last = useRef(props);
  useEffect(() => {
    last.current = props;
  });
  useEffect(
    () => () => {
      if (isOpen.current) last.current.onVanish();
    },
    [],
  );
  return (
    <Sheet
      title={title}
      button={button}
      buttonLabel={buttonLabel}
      buttonClassName={page.button}
      isQuestion
      onToggle={(open) => {
        isOpen.current = open;
      }}
    >
      {(close) => (
        <div className={styles.confirm}>
          {children}
          <p role="status" className={styles.obstacle}>
            {obstacle}
          </p>
          <p role="alert" className={page.error}>
            {action.error !== null && messageFor(action.error)}
          </p>
          <button
            type="button"
            className={styles.danger}
            disabled={action.isPending || Boolean(obstacle)}
            onClick={async () => {
              if (!(await action.run(run))) return;
              close();
              props.onDone();
            }}
          >
            {labels[action.isPending ? 1 : 0]}
          </button>
        </div>
      )}
    </Sheet>
  );
}
