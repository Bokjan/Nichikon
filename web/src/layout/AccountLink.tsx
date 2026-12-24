import { NavLink } from 'react-router';
import { AccountIcon } from './icons';
import styles from './Links.module.css';

export function AccountLink({ onSelect }: { onSelect?: () => void }) {
  return (
    <NavLink to="/account" className={styles.link ?? ''} onClick={onSelect}>
      <AccountIcon />
      アカウント
    </NavLink>
  );
}
