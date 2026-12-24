import type { Site } from '../api/client';
import { useSession } from '../session/context';
import ui from '../ui/ui.module.css';
import { AccountLinks } from './AccountLinks';
import { LicencesLink } from './LicencesLink';
import { LogoutButton } from './LogoutButton';
import { ReloadButton } from './ReloadButton';
import { ScreenLinks } from './ScreenLinks';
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
      <p className={styles.brand}>
        <img src="/icon.svg" alt="" width="28" height="28" className={ui.icon} />
        Nichikon
      </p>
      {sites.length > 1 && (
        <nav aria-labelledby="sidebar-sites">
          <h2 id="sidebar-sites" className={styles.title}>
            住まい
          </h2>
          <SiteLinks sites={sites} />
        </nav>
      )}
      {site && (
        <nav aria-label="メニュー">
          <ScreenLinks site={site} />
        </nav>
      )}
      <div className={styles.account}>
        <p className={styles.user}>{account.username}</p>
        <AccountLinks />
        <LogoutButton />
        <LicencesLink />
        <ReloadButton />
      </div>
    </div>
  );
}
