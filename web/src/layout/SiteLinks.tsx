import { Link, useLocation, useMatch } from 'react-router';
import type { Site } from '../api/client';
import { person } from '../format';
import { Badge } from '../ui/Badge';
import { CheckIcon, HouseIcon } from '../ui/icons';
import styles from './Links.module.css';
import { isAmbiguous } from './sites';

/** 「共有」 marks a site that belongs to somebody else. */
export function SharedMark({ site }: { site: Site }) {
  return site.role === 'viewer' ? <Badge>共有</Badge> : null;
}

interface Props {
  sites: readonly Site[];
  /** Which one has the tick. On a screen that belongs to no home, no link leads to where one is. */
  chosen?: Site | undefined;
  /** In the menu of a wide screen, whose list is narrower: the tick is in place of the icon. */
  isMenu?: boolean;
  onSelect?: () => void;
}

/**
 * The homes to choose from. The screen stays the same, and so does what is chosen on it: in the history the day
 * and the comparison, and whether 「現在」 has all of the screen. The settings of a home that is shared cannot be
 * seen, and the steps for a new home are only for that one.
 */
export function SiteLinks({ sites, chosen, isMenu, onSelect }: Props) {
  const { id: here, '*': screen } = useMatch('/sites/:id/*')?.params ?? {};
  const { search } = useLocation();
  const isSettings = screen?.split('/')[0] === 'settings';
  const pathOf = (site: Site) => {
    if (isSettings) return `/sites/${site.id}${site.role === 'owner' ? '/settings' : ''}`;
    return `/sites/${site.id}${screen ? `/${screen}` : ''}${search}`;
  };
  const currentOf = (site: Site) => {
    if (String(site.id) === here) return 'page';
    return site.id === chosen?.id ? 'true' : undefined;
  };
  return (
    <ul className={styles.list} data-menu={isMenu}>
      {sites.map((site) => (
        <li key={site.id}>
          <Link
            to={pathOf(site)}
            className={styles.home}
            aria-current={currentOf(site)}
            onClick={onSelect}
          >
            {!isMenu && <HouseIcon />}
            <span className={styles.name}>
              {site.name} <SharedMark site={site} />
              {site.shared_by !== null && isAmbiguous(site, sites) && (
                <span className={styles.owner}>{person(site.shared_by)}</span>
              )}
            </span>
            <span className={styles.check}>
              <CheckIcon />
            </span>
          </Link>
        </li>
      ))}
    </ul>
  );
}
