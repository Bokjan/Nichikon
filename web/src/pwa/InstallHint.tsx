import styles from '../pages/AccountPage.module.css';
import { dismissInstall, install, useInstallWay } from './install';

/** Says how to put the program on the home screen, until it is there or the user does not want to know. */
export function InstallHint() {
  const way = useInstallWay();
  if (way === null) return null;
  return (
    <section className={styles.section}>
      <h2>アプリとして使う</h2>
      {way === 'button' ? (
        <p>
          ホーム画面やデスクトップに追加すると、アイコンから、ブラウザの枠のない画面で開けます。
        </p>
      ) : (
        <>
          <p>
            ホーム画面に追加すると、アイコンから、ブラウザの枠のない画面で開けます。はじめて開いたときに、もう一度ログインが必要になることがあります。
          </p>
          <ol className={styles.steps}>
            <li>
              ブラウザの共有ボタン（四角から上に矢印が出た形）を押します。見当たらなければ、「…」の中にあります。
            </li>
            <li>
              一覧を上に動かして、「ホーム画面に追加」を選びます。なければ、Safari
              で開き直してください。
            </li>
          </ol>
        </>
      )}
      <div className={styles.buttons}>
        {way === 'button' && (
          <button type="button" className={styles.button} onClick={() => void install()}>
            追加する
          </button>
        )}
        <button type="button" className={styles.button} onClick={dismissInstall}>
          この案内を表示しない
        </button>
      </div>
    </section>
  );
}
