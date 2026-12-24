import { NavLink } from 'react-router';
import styles from './Links.module.css';

export function LicencesLink({ onSelect }: { onSelect?: () => void }) {
  return (
    <NavLink to="/licenses" className={`${styles.link} ${styles.small}`} onClick={onSelect}>
      ライセンス
    </NavLink>
  );
}
