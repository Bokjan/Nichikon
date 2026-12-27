import { type ReactNode, useId } from 'react';
import styles from './Switch.module.css';
import ui from './ui.module.css';

interface Props {
  label: ReactNode;
  /** Below the label, in small letters. */
  remark?: ReactNode;
  isOn: boolean;
  /** Said instead of 「オン」 or 「オフ」 as long as the change is not certain. */
  pending?: string | undefined;
  /** It keeps the focus, but does nothing. */
  isDisabled?: boolean;
  onChange: (isOn: boolean) => void;
}

/** A row that turns something on and off at once. Its state is said in words as well. */
export function Switch({ label, remark, isOn, pending, isDisabled, onChange }: Props) {
  const id = useId();
  return (
    <button
      type="button"
      role="switch"
      className={`${ui.row} ${styles.row}`}
      aria-checked={isOn}
      aria-labelledby={id}
      aria-describedby={remark ? `${id}-remark` : undefined}
      aria-disabled={isDisabled || undefined}
      aria-busy={pending !== undefined || undefined}
      onClick={() => !isDisabled && onChange(!isOn)}
    >
      <span className={styles.text}>
        <span id={id}>{label}</span>
        {remark && (
          <span id={`${id}-remark`} className={styles.remark}>
            {' '}
            {remark}
          </span>
        )}
      </span>
      {/* Screen readers get it from the state. */}
      <span className={styles.state} aria-hidden="true">
        {pending ?? (isOn ? 'オン' : 'オフ')}
      </span>
      <span className={styles.track} aria-hidden="true" />
    </button>
  );
}
