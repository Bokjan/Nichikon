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
              「…」を押し、「共有」を選びます。「…」がなければ、共有ボタン（四角から上に矢印が出た形）を押します。
            </li>
            <li>
              「ホーム画面に追加」を選びます。見当たらなければ、「その他」を押すか、一覧を上に動かします。
            </li>
            <li>「追加」を押します。「ウェブアプリとして開く」があれば、オンのままにします。</li>
          </ol>
          <p>Safari 以外のブラウザに「ホーム画面に追加」がなければ、Safari で開いてください。</p>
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
