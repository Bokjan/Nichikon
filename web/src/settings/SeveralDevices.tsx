import { CopyBox } from './CopyBox';
import { collectorCommand } from './command';
import styles from './Settings.module.css';
import { useSystem } from './useSystem';

/** The way out if a collector finds several devices at first and cannot know which one is meant. */
export function SeveralDevices() {
  const { system, choice } = useSystem();
  const isWindows = system === 'windows';
  return (
    <div className={styles.other}>
      {choice}
      <ol className={styles.instructions}>
        <li>
          <p>
            コレクターを動かしているコンピューターで、
            {isWindows ? '「ターミナル（管理者）」を開き、' : ''}
            次のコマンドを実行します。見つかった機器の IP
            アドレスが「addresses=」の後に表示されます。
          </p>
          <CopyBox label="確認するコマンド" text={collectorCommand(system, 'status')} />
        </li>
        <li>
          <p>どれがご自分の機器かを、ルーターの画面などで確認します。</p>
        </li>
        <li>
          <p>次のコマンドの IP アドレスを、ご自分の機器のものに替えて実行します。</p>
          <CopyBox
            label="機器を選ぶコマンド"
            text={collectorCommand(system, 'install --device-ip 192.168.1.20')}
          />
          <p>
            この後は、ほかのアドレスを探しません。機器の IP
            アドレスが変わらないように、ルーターで固定してください。自動で探す設定に戻すには、IP
            アドレスの代わりに <code>auto</code> と入力します。
          </p>
        </li>
      </ol>
      <p>
        見つかると、型番と製造番号が表示されます。違う機器だった場合は、外してからやり直せます。
      </p>
    </div>
  );
}
