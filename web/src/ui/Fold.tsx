import type { ReactNode } from 'react';
import { ChevronDownIcon } from '../layout/icons';
import styles from './Fold.module.css';
import ui from './ui.module.css';

interface Props {
  /** Within a card, where it is a row without one of its own. */
  isInner?: boolean;
  title: string;
  /** Whether it is open at first. */
  isOpen?: boolean;
  children: ReactNode;
}

/** A card of which only the title is there until it is wanted: for what few people need, and nobody often. */
export function Fold({ title, isInner = false, isOpen = false, children }: Props) {
  return (
    <details
      className={
        isInner ? `${styles.fold} ${styles.inner}` : `${ui.card} ${ui.group} ${styles.fold}`
      }
      open={isOpen}
    >
      <summary className={ui.row}>
        {title}
        <ChevronDownIcon />
      </summary>
      <div className={styles.body}>{children}</div>
    </details>
  );
}
