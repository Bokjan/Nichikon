import type { Site } from '../api/client';
import styles from './BottomBar.module.css';
import { ScreenLinks } from './ScreenLinks';

/** The screens, at the bottom of a phone where a thumb reaches them. */
export function BottomBar({ site }: { site: Site }) {
  return (
    <nav aria-label="メニュー" className={styles.bar}>
      <ScreenLinks site={site} isBar />
    </nav>
  );
}
