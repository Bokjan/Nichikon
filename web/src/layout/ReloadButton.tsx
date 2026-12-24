import { isStandalone } from '../pwa/install';
import styles from './Links.module.css';

/** Only for a window without the buttons of a browser. Everything on the screen renews itself, but who knows. */
export function ReloadButton() {
  if (!isStandalone()) return null;
  return (
    <button
      type="button"
      className={`${styles.link} ${styles.small}`}
      onClick={() => window.location.reload()}
    >
      画面を再読み込み
    </button>
  );
}
