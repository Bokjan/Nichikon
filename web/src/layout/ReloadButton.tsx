import { isStandalone } from '../pwa/install';
import { ReloadIcon } from './icons';
import styles from './Links.module.css';

/** Only for a window without the buttons of a browser. Everything on the screen renews itself, but who knows. */
export function ReloadButton() {
  if (!isStandalone()) return null;
  return (
    <li>
      <button type="button" className={styles.link} onClick={() => window.location.reload()}>
        <ReloadIcon />
        画面を再読み込み
      </button>
    </li>
  );
}
