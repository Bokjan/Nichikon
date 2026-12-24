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
        蓄電システムと同じ家のネットワークにある、いつも動いているコンピューターで実行します。Nichikon
        のソースコードと Rust が必要です。
      </p>
      <ol className={styles.instructions}>
        <li>
          <p>ソースコードのフォルダーで、次のコマンドを実行します。</p>
          <CopyBox label="コマンド" text={collectorCommand(origin, siteId)} />
        </li>
        <li>
          <p>
            「認証情報:」と表示されたら、{token ? '次の' : '発行したときに控えた'}
            認証情報を貼り付けて、Enter を押します。貼り付けても、画面には何も表示されません。
          </p>
          {token && (
            <>
              <CopyBox label="認証情報" text={token} />
              <p className={styles.important}>
                この認証情報は、この画面を離れると二度と表示できません。collector
                を起動し直すときにも使うため、パスワード管理ソフトなどに保存してください。なくしたときは、発行し直せます。
              </p>
            </>
          )}
        </li>
      </ol>
      <p>
        collector
        が動くのは、コマンドを実行したウィンドウ（ターミナル）を開いている間だけです。ウィンドウを閉じたり、そのコンピューターを再起動したりした後は、もう一度コマンドを実行してください。
      </p>
      {isLoopback(origin) && (
        <p>
          今のアドレス（{origin}
          ）は、このコンピューターの中だけで通じます。別のコンピューターで動かすときは、そこから開けるアドレスでこの画面を開き直してください。
        </p>
      )}
      {isOpenHttp(origin) && (
        <p>
          今のアドレスは暗号化されていません（http）。認証情報と測定値を途中で読まれるおそれがあるため、信頼できるネットワークの中だけで使ってください。
        </p>
      )}
      <details className={styles.help}>
        <summary>つながらないときは</summary>
        <ul>
          <li>
            collector の表示に「check COLLECTOR_TOKEN」とあれば、認証情報が違います。Ctrl-C
            で止めて、もう一度実行してください。
          </li>
          <li>
            「needs UDP port 3610」とあれば、同じコンピューターで別の ECHONET Lite
            のソフトが動いています。それを止めてください。
          </li>
          <li>
            「cannot connect to the server」とあれば、そのコンピューターから {origin}
            &nbsp;を開けるか確かめてください。
          </li>
          <li>データは、ホームフォルダーの {dataDir(siteId)}&nbsp;に保存されます。</li>
        </ul>
      </details>
    </div>
  );
}
