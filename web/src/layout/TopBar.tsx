import type { Site } from '../api/client';
import { useSession } from '../session/context';
import { AccountLinks } from './AccountLinks';
import { ChevronDownIcon, MenuIcon } from './icons';
import { LicencesLink } from './LicencesLink';
import { LogoutButton } from './LogoutButton';
import { ReloadButton } from './ReloadButton';
import { Sheet } from './Sheet';
import { SharedMark, SiteLinks } from './SiteLinks';
import styles from './TopBar.module.css';

interface Props {
  sites: readonly Site[];
  site: Site | undefined;
}

/** The top of the screen on a phone. */
export function TopBar({ sites, site }: Props) {
  const { account } = useSession();
  const name = (
    <>
      <span className={styles.name}>{site?.name ?? 'Nichikon'}</span>
      {site && <SharedMark site={site} />}
    </>
  );
  return (
    <header className={styles.bar}>
      <div className={styles.site}>
        {sites.length > 1 ? (
          <Sheet
            title="住まいの切り替え"
            buttonLabel={site ? `${site.name}、住まいを切り替える` : '住まいを選ぶ'}
            button={
              <>
                {name}
                <ChevronDownIcon />
              </>
            }
          >
            {(close) => (
              <nav aria-label="住まい">
                <SiteLinks sites={sites} onSelect={close} />
              </nav>
            )}
          </Sheet>
        ) : (
          <p className={styles.plain}>{name}</p>
        )}
      </div>
      <Sheet title={account.username} buttonLabel="メニュー" button={<MenuIcon />}>
        {(close) => (
          <>
            <AccountLinks onSelect={close} />
            <LogoutButton />
            <LicencesLink onSelect={close} />
            <ReloadButton />
          </>
        )}
      </Sheet>
    </header>
  );
}
