import { Link, NavLink, useLocation } from 'react-router';
import { useSession } from '../session/context';
import { UsersIcon } from '../ui/icons';
import { isOfAccount } from './account';
import { Initial } from './Initial';
import styles from './Sidebar.module.css';
import { Words } from './Words';

/** What belongs to no home. The screen for administrators is only shown to them. */
export function AccountLinks() {
  const { account } = useSession();
  const isHere = isOfAccount(useLocation().pathname);
  return (
    <ul>
      {account.is_admin && (
        <li>
          <NavLink to="/admin" className={styles.row ?? ''}>
            <span className={styles.lead}>
              <UsersIcon />
            </span>
            <Words>サーバーの管理</Words>
          </NavLink>
        </li>
      )}
      <li>
        <Link
          to="/account"
          className={`${styles.row} ${styles.account}`}
          aria-current={isHere ? 'page' : undefined}
        >
          <span className={styles.lead}>
            <Initial username={account.username} />
          </span>
          <Words tip={`アカウント（${account.username}）`}>
            <span className={styles.username}>{account.username}</span>{' '}
            <span className={styles.small}>アカウント</span>
          </Words>
        </Link>
      </li>
    </ul>
  );
}
