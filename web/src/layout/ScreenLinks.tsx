import type { ReactNode } from 'react';
import { NavLink } from 'react-router';
import type { Site } from '../api/client';
import { HistoryIcon, NoticesIcon, NowIcon, SettingsIcon } from '../ui/icons';
import ui from '../ui/ui.module.css';
import links from './Links.module.css';
import { NEW, noticesName } from './notices';
import styles from './Sidebar.module.css';
import { Words } from './Words';

interface Props {
  site: Site;
  /** Side by side, with the names below the icons. */
  isBar?: boolean;
  /** Something has happened that the user has not seen. */
  hasNew?: boolean;
}

/**
 * The screens of a home. Only its owner has settings to change. On a phone, the way to 「お知らせ」 is at the top.
 */
export function ScreenLinks({ site, isBar, hasNew = false }: Props) {
  const link = (isBar ? links.tab : styles.row) ?? '';
  const show = (icon: ReactNode, name: string) =>
    isBar ? (
      <>
        {icon}
        {name}
      </>
    ) : (
      <>
        <span className={styles.lead}>{icon}</span>
        <Words>{name}</Words>
      </>
    );
  return (
    <ul className={isBar ? links.tabs : undefined}>
      <li>
        <NavLink to={`/sites/${site.id}`} end className={link}>
          {show(<NowIcon />, '現在')}
        </NavLink>
      </li>
      <li>
        <NavLink to={`/sites/${site.id}/history`} className={link}>
          {show(<HistoryIcon />, '履歴')}
        </NavLink>
      </li>
      {!isBar && (
        <li>
          <NavLink to={`/sites/${site.id}/notices`} className={link}>
            <span className={styles.lead}>
              <NoticesIcon hasNew={hasNew} />
            </span>
            <Words tip={noticesName(hasNew)}>
              お知らせ
              {hasNew && <span className={ui.hidden}>{NEW}</span>}
            </Words>
          </NavLink>
        </li>
      )}
      {site.role === 'owner' && (
        <li>
          <NavLink to={`/sites/${site.id}/settings`} className={link}>
            {show(<SettingsIcon />, '設定')}
          </NavLink>
        </li>
      )}
    </ul>
  );
}
