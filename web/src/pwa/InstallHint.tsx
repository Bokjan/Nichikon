import styles from '../ui/Entry.module.css';
import { Fold } from '../ui/Fold';
import form from '../ui/Form.module.css';
import { Section } from '../ui/Section';
import ui from '../ui/ui.module.css';
import { dismissInstall, install, useInstallWay } from './install';

/** Says how to put the program on the home screen, until it is there or the user does not want to know. */
export function InstallHint() {
  const way = useInstallWay();
  if (way === null) return null;
  return (
    <Section title="アプリとして使う">
      {way === 'button' ? (
        <p>ホーム画面やデスクトップに追加すると、ほかのアプリと同じようにアイコンから開けます。</p>
      ) : (
        <>
          <p>
            ホーム画面に追加すると、ほかのアプリと同じようにアイコンから開けます。最初に開くときに、もう一度ログインが必要な場合があります。
          </p>
          <Fold isInner title="追加の手順">
            <HomeScreenSteps />
          </Fold>
        </>
      )}
      <div className={styles.row}>
        {way === 'button' && (
          <button
            type="button"
            className={`${ui.action} ${form.submit}`}
            onClick={() => void install()}
          >
            追加する
          </button>
        )}
        <button
          type="button"
          // Alone, it is as wide as its text.
          className={way === 'button' ? `${ui.action} ${form.submit}` : ui.action}
          onClick={dismissInstall}
        >
          今後表示しない
        </button>
      </div>
    </Section>
  );
}

/** How an iPhone or iPad puts the program on its Home Screen. Follows iOS 26. */
export function HomeScreenSteps() {
  return (
    <>
      <ol>
        <li>
          「…」を押し、「共有」を選びます。「…」がなければ、共有ボタン（四角から上向きの矢印が出たマーク）を押します。
        </li>
        <li>
          「ホーム画面に追加」を選びます。見当たらなければ、「その他」を押すか、下にスクロールします。
        </li>
        <li>「追加」を押します。「ウェブアプリとして開く」があれば、オンのままにします。</li>
      </ol>
      <p>
        Safari以外のブラウザで「ホーム画面に追加」が見つからない場合は、Safariで開いてください。
      </p>
    </>
  );
}
