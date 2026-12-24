import { Link, NavLink, useLocation } from 'react-router';
import { useSession } from '../session/context';
import { UsersIcon } from './icons';
import styles from './Links.module.css';
import { ReloadButton } from './ReloadButton';

/** What belongs to the account. The licences are listed there, too. */
const ACCOUNT = /^\/(account|licenses)(\/|$)/;

/** What belongs to no home. The screen for administrators is only shown to them. */
export function AccountLinks({ onSelect }: { onSelect?: () => void }) {
  const { account } = useSession();
  const isHere = ACCOUNT.test(useLocation().pathname);
  const [initial] = account.username;
  return (
    <ul className={styles.list}>
      <ReloadButton />
      {account.is_admin && (
        <li>
          <NavLink to="/admin" className={styles.link ?? ''} onClick={onSelect}>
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
          onClick={onSelect}
        >
          <span className={styles.initial} aria-hidden="true">
            {initial?.toUpperCase()}
          </span>
          <span className={styles.name}>
            <span className={styles.username}>{account.username}</span>{' '}
            <span className={styles.small}>アカウント</span>
          </span>
        </Link>
      </li>
    </ul>
  );
}
