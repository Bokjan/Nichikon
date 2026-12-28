import { useLayoutEffect, useRef } from 'react';
import type { Site } from '../api/client';
import { APP_NAME } from '../name';
import { CollapseIcon, ExpandIcon } from '../ui/icons';
import ui from '../ui/ui.module.css';
import { AccountLinks } from './AccountLinks';
import { HomeSwitcher } from './HomeSwitcher';
import { collapseMenu, useCollapsed } from './menu';
import { ScreenLinks } from './ScreenLinks';
import styles from './Sidebar.module.css';
import { Words } from './Words';

interface Props {
  sites: readonly Site[];
  site: Site | undefined;
  /** Something has happened that the user has not seen. */
  hasNew: boolean;
}

/** The left side on a wide screen: two cards, which can be made as narrow as their icons. */
export function Sidebar({ sites, site, hasNew }: Props) {
  const isCollapsed = useCollapsed();
  const menu = useRef<HTMLDivElement>(null);
  const place = () => placeTips(menu.current);
  // The button that was pressed keeps the mouse and the focus, so nothing else tells that its name is there now.
  useLayoutEffect(() => {
    if (isCollapsed) placeTips(menu.current);
  }, [isCollapsed]);
  const card = `${ui.card} ${styles.card}`;
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: nothing can be done with it, only the names are placed
    <div
      ref={menu}
      className={styles.sidebar}
      data-usual
      data-collapsed={isCollapsed || undefined}
      onPointerOver={place}
      onFocus={place}
      onScroll={place}
    >
      <p className={styles.brand}>
        <img src="/icon.svg" alt="" className={`${ui.icon} ${styles.icon}`} />
        <span className={styles.words}>{APP_NAME}</span>
      </p>
      {(site || sites.length > 1) && (
        <div className={card}>
          {sites.length > 1 && <HomeSwitcher sites={sites} site={site} />}
          {site && (
            <nav aria-label="メニュー">
              <ScreenLinks site={site} hasNew={hasNew} />
            </nav>
          )}
        </div>
      )}
      <div className={`${card} ${styles.foot}`}>
        {/* Its name says what it does, and for screen readers nothing is hidden. So it has no `aria-expanded`. */}
        <button type="button" className={styles.row} onClick={() => collapseMenu(!isCollapsed)}>
          <span className={styles.lead}>{isCollapsed ? <ExpandIcon /> : <CollapseIcon />}</span>
          <Words>{isCollapsed ? 'メニューを広げる' : 'メニューを畳む'}</Words>
        </button>
        <AccountLinks />
      </div>
    </div>
  );
}

/** The names beside the icons are placed in the window: within the menu, which can be scrolled, they would be cut off. */
function placeTips(menu: HTMLElement | null) {
  for (const tip of menu?.querySelectorAll<HTMLElement>(`.${styles.tip}`) ?? []) {
    const row = tip.parentElement?.getBoundingClientRect();
    if (row) tip.style.top = `${row.top + row.height / 2}px`;
  }
}
