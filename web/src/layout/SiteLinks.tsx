import { NavLink, useLocation, useMatch } from 'react-router';
import type { Site } from '../api/client';
import { Badge } from '../ui/Badge';
import { CheckIcon, HouseIcon } from './icons';
import styles from './Links.module.css';

/** 「共有」 marks a site that belongs to somebody else. */
export function SharedMark({ site }: { site: Site }) {
  return site.role === 'viewer' ? <Badge>共有</Badge> : null;
}

interface Props {
  sites: readonly Site[];
  onSelect?: () => void;
}

/**
 * The homes to choose from. The screen stays the same, and so does what is chosen on it: in the history the day
 * and the comparison, and whether 「現在」 has all of the screen. The settings of a home that is shared cannot be seen, and the steps for a new home are only for that
 * one.
 */
export function SiteLinks({ sites, onSelect }: Props) {
  const screen = useMatch('/sites/:id/*')?.params['*'];
  const { search } = useLocation();
  const isSettings = screen?.split('/')[0] === 'settings';
  const pathOf = (site: Site) => {
    if (isSettings) return `/sites/${site.id}${site.role === 'owner' ? '/settings' : ''}`;
    return `/sites/${site.id}${screen ? `/${screen}` : ''}${search}`;
  };
  /** Two people can have given their homes the same name. */
  const isAmbiguous = ({ id, name }: Site) =>
    sites.some((other) => other.id !== id && other.name === name);
  return (
    <ul className={styles.list}>
      {sites.map((site) => (
        <li key={site.id}>
          <NavLink to={pathOf(site)} className={styles.home ?? ''} onClick={onSelect}>
            <HouseIcon />
            <span className={styles.name}>
              {site.name} <SharedMark site={site} />
              {site.shared_by !== null && isAmbiguous(site) && (
                <span className={styles.owner}>{site.shared_by}</span>
              )}
            </span>
            <span className={styles.check}>
              <CheckIcon />
            </span>
          </NavLink>
        </li>
      ))}
    </ul>
  );
}
