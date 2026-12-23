import { NavLink } from 'react-router';
import type { Site } from '../api/client';
import { useSession } from '../session/context';
import { NowIcon } from './icons';
import { LicencesLink } from './LicencesLink';
import links from './Links.module.css';
import { LogoutButton } from './LogoutButton';
import styles from './Sidebar.module.css';
import { SiteLinks } from './SiteLinks';

interface Props {
  sites: readonly Site[];
  site: Site | undefined;
}

/** The left side on a wide screen. */
export function Sidebar({ sites, site }: Props) {
  const { account } = useSession();
  return (
    <div className={styles.sidebar}>
      <p className={styles.brand}>Nichikon</p>
      {sites.length > 1 && (
        <nav aria-labelledby="sidebar-sites">
          <h2 id="sidebar-sites" className={styles.title}>
            家
          </h2>
          <SiteLinks sites={sites} />
        </nav>
      )}
      {site && (
        <nav aria-label="メニュー">
          <ul className={links.list}>
            <li>
              <NavLink to={`/sites/${site.id}`} end className={links.link ?? ''}>
                <NowIcon />
                現在
              </NavLink>
            </li>
          </ul>
        </nav>
      )}
      <div className={styles.account}>
        <p className={styles.user}>{account.username}</p>
        <LogoutButton />
        <LicencesLink />
      </div>
    </div>
  );
}
