import { NavLink, useLocation, useMatch } from 'react-router';
import type { Site } from '../api/client';
import { CheckIcon, HouseIcon } from './icons';
import styles from './Links.module.css';

/** 「共有」 marks a site that belongs to somebody else. */
export function SharedMark({ site }: { site: Site }) {
  return site.role === 'viewer' ? <span className={styles.shared}>共有</span> : null;
}

interface Props {
  sites: readonly Site[];
  onSelect?: () => void;
}

/** The homes to choose from. The screen stays the same, and in the history the day and the comparison as well. */
export function SiteLinks({ sites, onSelect }: Props) {
  const screen = useMatch('/sites/:id/*')?.params['*'];
  const { search } = useLocation();
  return (
    <ul className={styles.list}>
      {sites.map((site) => (
        <li key={site.id}>
          <NavLink
            to={`/sites/${site.id}${screen ? `/${screen}${search}` : ''}`}
            className={styles.link ?? ''}
            onClick={onSelect}
          >
            <HouseIcon />
            <span className={styles.name}>
              {site.name} <SharedMark site={site} />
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
