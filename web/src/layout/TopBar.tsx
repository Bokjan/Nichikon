import { Link, NavLink, useLocation } from 'react-router';
import type { Site } from '../api/client';
import { APP_NAME } from '../name';
import { useSession } from '../session/context';
import { ChevronDownIcon, NoticesIcon } from '../ui/icons';
import { Sheet } from '../ui/Sheet';
import { isOfAccount } from './account';
import { Initial } from './Initial';
import { noticesName } from './notices';
import { SharedMark, SiteLinks } from './SiteLinks';
import styles from './TopBar.module.css';

interface Props {
  sites: readonly Site[];
  site: Site | undefined;
  /** Something has happened that the user has not seen. */
  hasNew: boolean;
}

/** The top of the screen on a phone. */
export function TopBar({ sites, site, hasNew }: Props) {
  const { username } = useSession().account;
  const isHere = isOfAccount(useLocation().pathname);
  const name = (
    <>
      <span className={styles.name}>{site?.name ?? APP_NAME}</span>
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
      <div className={styles.links}>
        {site && (
          <NavLink
            to={`/sites/${site.id}/notices`}
            className={styles.link ?? ''}
            aria-label={noticesName(hasNew)}
          >
            <NoticesIcon hasNew={hasNew} />
          </NavLink>
        )}
        <Link
          to="/account"
          className={styles.link}
          aria-label={`アカウント（${username}）`}
          aria-current={isHere ? 'page' : undefined}
        >
          <Initial username={username} />
        </Link>
      </div>
    </header>
  );
}
