import { useStore } from '../session/context';
import { LogoutIcon } from './icons';
import styles from './Links.module.css';

export function LogoutButton() {
  const store = useStore();
  return (
    <button type="button" className={styles.link} onClick={() => void store.logout()}>
      <LogoutIcon />
      ログアウト
    </button>
  );
}
