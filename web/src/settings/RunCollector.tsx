import { tight } from '../format';
import { Fold } from '../ui/Fold';
import { CopyBox } from './CopyBox';
import {
  collectorCommand,
  installCommand,
  isLoopback,
  isOpenHttp,
  type System,
  updateCommand,
} from './command';
import styles from './Settings.module.css';
import { TROUBLES } from './trouble';
import { useSystem } from './useSystem';

interface Props {
  /** Only right after it has been issued. */
  token: string | null;
}

/** How to install a collector for a home, and what comes later. */
export function RunCollector({ token }: Props) {
  const { origin } = window.location;
  const { system, choice } = useSystem();
  return (
    <div className={styles.run}>
      <p>
        蓄電システムと同じネットワークにつながっていて、いつも動いているコンピューターにインストールします。コンピューターが起動すると、自動で動き始めます。スリープしない設定になっているか確認してください。
        {system === 'macos' &&
          'FileVault を使っている場合は、再起動の後、一度ログインするまで動きません。'}
      </p>
      {choice}
      <ol className={styles.instructions}>
        <li>
          <p>{TERMINAL[system]}</p>
          <CopyBox label="コマンド" text={installCommand(system, origin)} />
          {system !== 'windows' && (
            <p>
              途中でパスワードを聞かれたら、そのコンピューターのパスワードを入力します。入力しても、画面には何も表示されません。
            </p>
          )}
        </li>
        <li>
          <p>
            「Credential」と表示されたら、
            {token ? '次の認証情報' : '発行したときに表示された認証情報'}
            を貼り付けて Enter を押します。貼り付けるには {PASTE[system]}
            。これも画面には表示されません。
          </p>
          {token && (
            <>
              <CopyBox label="認証情報" text={token} />
              <p>
                この画面を離れると、認証情報はもう表示できません。「Connected.」と表示された後は、控えておく必要はありません。
              </p>
            </>
          )}
        </li>
        <li>
          <p>「Connected.」と表示されたら完了です。ウィンドウは閉じてもかまいません。</p>
        </li>
      </ol>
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
      <div>
        <Fold isInner title="うまくいかないとき">
          <p>コンピューターに次のような文が表示された場合は、このようにしてください。</p>
          <dl className={styles.troubles}>
            {TROUBLES.filter(({ systems }) => systems?.includes(system) ?? true).map(
              ({ said, help }) => (
                <div key={said}>
                  <dt lang="en">{said}</dt>
                  <dd>{help}</dd>
                </div>
              ),
            )}
          </dl>
        </Fold>
        <Fold isInner title="状態を確認する">
          <div className={styles.run}>
            <CopyBox label="確認するコマンド" text={collectorCommand(system, 'status')} />
            <p>動いているかどうかと、最近の記録が表示されます。</p>
          </div>
        </Fold>
        <Fold isInner title="更新する・再起動する">
          <div className={styles.run}>
            <CopyBox label="更新するコマンド" text={updateCommand(system)} />
            <p>
              最新のバージョンになり、コレクターが再起動します。設定と認証情報、まだ送っていない測定値は残ります。
            </p>
          </div>
        </Fold>
        <Fold isInner title="削除する">
          <div className={styles.run}>
            <CopyBox label="削除するコマンド" text={collectorCommand(system, 'uninstall')} />
            <p>
              まだ送っていない測定値があれば、それだけがコンピューターに残り、もう一度インストールすると送られます。残さずに削除するには、コマンドの最後に{' '}
              <code>--delete-data</code> を付けます。
            </p>
          </div>
        </Fold>
      </div>
    </div>
  );
}

const TERMINAL: Record<System, string> = {
  linux: `そのコンピューターのターミナルで、次のコマンドを実行します。Raspberry Pi も同じです（${tight(64, 'ビット')}版の OS が必要です）。`,
  macos: 'その Mac で「ターミナル」を開き、次のコマンドを実行します。',
  windows:
    'スタートボタンを右クリックして「ターミナル（管理者）」か「Windows PowerShell（管理者）」を選び、次のコマンドを実行します。',
};

/** Goes on with a full stop. */
const PASTE: Record<System, string> = {
  linux: 'Ctrl+Shift+V を押します',
  macos: 'command+V を押します',
  windows: 'Ctrl+V を押すか、右クリックします',
};
