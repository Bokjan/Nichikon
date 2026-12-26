import type { ReactNode } from 'react';
import { NavLink } from 'react-router';
import type { Site } from '../api/client';
import { HistoryIcon, NowIcon, SettingsIcon } from './icons';
import links from './Links.module.css';
import styles from './Sidebar.module.css';
import { Words } from './Words';

interface Props {
  site: Site;
  /** Side by side, with the names below the icons. */
  isBar?: boolean;
}

/** The screens of a home. Only its owner has settings to change. */
export function ScreenLinks({ site, isBar }: Props) {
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
