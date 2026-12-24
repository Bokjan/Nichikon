import type { ReactNode } from 'react';
import { ChevronDownIcon } from '../layout/icons';
import styles from './Fold.module.css';
import ui from './ui.module.css';

interface Props {
  title: string;
  /** Whether it is open at first. */
  isOpen?: boolean;
  children: ReactNode;
}

/** A card of which only the title is there until it is wanted: for what few people need, and nobody often. */
export function Fold({ title, isOpen = false, children }: Props) {
  return (
    <details className={`${ui.card} ${ui.group} ${styles.fold}`} open={isOpen}>
      <summary className={ui.row}>
        {title}
        <ChevronDownIcon />
      </summary>
      <div className={styles.body}>{children}</div>
    </details>
  );
}
