import type { ReactNode } from 'react';
import ui from '../ui/ui.module.css';
import { useCollapsed } from './menu';
import styles from './Sidebar.module.css';

interface Props {
  /** For what is not said in one line. */
  tip?: string;
  children: ReactNode;
}

/**
 * What a row of the menu says beside its icon. If the menu is collapsed, screen readers still have it, and everybody
 * else sees it while the row has the mouse or the focus.
 */
export function Words({ tip, children }: Props) {
  const isCollapsed = useCollapsed();
  return (
    <>
      <span className={styles.words}>{children}</span>
      {isCollapsed && (
        <span className={`${ui.tip} ${styles.tip}`} aria-hidden="true">
          {tip ?? children}
        </span>
      )}
    </>
  );
}
