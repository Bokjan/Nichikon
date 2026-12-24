import { CopyBox } from './CopyBox';
import { collectorCommand, dataDir, isLoopback, isOpenHttp } from './command';
import styles from './Settings.module.css';

interface Props {
  siteId: number;
  /** Only right after it has been issued. */
  token: string | null;
}

/** How to run a collector for a home. */
export function RunCollector({ siteId, token }: Props) {
  const { origin } = window.location;
  return (
    <div className={styles.run}>
      <p>
        蓄電システムと同じネットワークにつながっていて、いつも動いているコンピューターで実行します。Nichikon
        のソースコードと Rust が必要です。
      </p>
      <ol className={styles.instructions}>
        <li>
          <p>ソースコードのフォルダーで、次のコマンドを実行します。</p>
          <CopyBox label="コマンド" text={collectorCommand(origin, siteId)} />
        </li>
        <li>
          <p>
            「認証情報:」と表示されたら、{token ? '次の' : '保存しておいた'}
            認証情報を貼り付けて Enter を押します。貼り付けても、画面には何も表示されません。
          </p>
          {token && (
            <>
              <CopyBox label="認証情報" text={token} />
              <p className={styles.important}>
                この画面を離れると、認証情報はもう表示できません。コレクターを再起動するときにも使うため、パスワード管理アプリなどに保存してください。なくした場合は、発行し直せます。
              </p>
            </>
          )}
        </li>
      </ol>
      <p>
        コレクターが動くのは、コマンドを実行したウィンドウ（ターミナル）を開いている間だけです。ウィンドウを閉じたり、コンピューターを再起動したりした後は、もう一度コマンドを実行してください。
      </p>
      {isLoopback(origin) && (
        <p>
          いま開いているアドレス（{origin}
          ）は、このコンピューターでしか使えません。コレクターを別のコンピューターで動かす場合は、そこから開けるアドレスでこの画面を開き直してください。
        </p>
      )}
      {isOpenHttp(origin) && (
        <p>
          いま開いているアドレスは暗号化されていません（http）。認証情報や測定値を途中で読み取られるおそれがあるため、信頼できるネットワークの中だけで使ってください。
        </p>
      )}
      <p className={styles.muted}>
        データはホームフォルダーの {dataDir(siteId)}&nbsp;に保存されます。
      </p>
      <div className={styles.problems}>
        <p className={styles.important}>つながらないとき：コレクターの表示を選んでください</p>
        <details className={styles.help}>
          <summary>check COLLECTOR_TOKEN</summary>
          <p>認証情報が違います。Ctrl-C で止めて、もう一度実行してください。</p>
        </details>
        <details className={styles.help}>
          <summary>needs UDP port 3610</summary>
          <p>
            同じコンピューターで ECHONET Lite
            を使う別のソフトが動いています。そのソフトを止めてください。
          </p>
        </details>
        <details className={styles.help}>
          <summary>cannot connect to the server</summary>
          <p>
            コレクターを動かしているコンピューターで {origin}
            &nbsp;を開けるか確認してください。
          </p>
        </details>
      </div>
    </div>
  );
}
