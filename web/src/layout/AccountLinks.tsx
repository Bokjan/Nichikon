import { Link, NavLink, useLocation } from 'react-router';
import { useSession } from '../session/context';
import { isOfAccount } from './account';
import { Initial } from './Initial';
import { UsersIcon } from './icons';
import styles from './Links.module.css';

/** What belongs to no home. The screen for administrators is only shown to them. */
export function AccountLinks() {
  const { account } = useSession();
  const isHere = isOfAccount(useLocation().pathname);
  return (
    <ul className={styles.list}>
      {account.is_admin && (
        <li>
          <NavLink to="/admin" className={styles.link ?? ''}>
            <UsersIcon />
            サーバーの管理
          </NavLink>
        </li>
      )}
      <li>
        <Link
          to="/account"
          className={`${styles.link} ${styles.account}`}
          aria-current={isHere ? 'page' : undefined}
        >
          <Initial username={account.username} />
          <span className={styles.name}>
            <span className={styles.username}>{account.username}</span>{' '}
            <span className={styles.small}>アカウント</span>
          </span>
        </Link>
      </li>
    </ul>
  );
}
