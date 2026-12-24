import { NavLink } from 'react-router';
import { useSession } from '../session/context';
import { AccountIcon, UsersIcon } from './icons';
import styles from './Links.module.css';

/** The screens that belong to no home. That for administrators is only shown to them. */
export function AccountLinks({ onSelect }: { onSelect?: () => void }) {
  const { account } = useSession();
  const className = styles.link ?? '';
  return (
    <>
      <NavLink to="/account" className={className} onClick={onSelect}>
        <AccountIcon />
        アカウント
      </NavLink>
      {account.is_admin && (
        <NavLink to="/admin" className={className} onClick={onSelect}>
          <UsersIcon />
          サーバーの管理
        </NavLink>
      )}
    </>
  );
}
