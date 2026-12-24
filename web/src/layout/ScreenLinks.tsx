import { NavLink } from 'react-router';
import type { Site } from '../api/client';
import { HistoryIcon, NowIcon, SettingsIcon } from './icons';
import links from './Links.module.css';

interface Props {
  site: Site;
  /** Side by side, with the names below the icons. */
  isBar?: boolean;
}

/** The screens of a home. Only its owner has settings to change. */
export function ScreenLinks({ site, isBar }: Props) {
  const link = (isBar ? links.tab : links.link) ?? '';
  return (
    <ul className={isBar ? links.tabs : links.list}>
      <li>
        <NavLink to={`/sites/${site.id}`} end className={link}>
          <NowIcon />
          現在
        </NavLink>
      </li>
      <li>
        <NavLink to={`/sites/${site.id}/history`} className={link}>
          <HistoryIcon />
          履歴
        </NavLink>
      </li>
      {site.role === 'owner' && (
        <li>
          <NavLink to={`/sites/${site.id}/settings`} className={link}>
            <SettingsIcon />
            設定
          </NavLink>
        </li>
      )}
    </ul>
  );
}
