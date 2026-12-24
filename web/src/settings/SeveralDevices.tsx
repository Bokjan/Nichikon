import styles from './Settings.module.css';

/** The way out if a collector finds several devices at first and cannot know which one is meant. */
export function SeveralDevices() {
  return (
    <div className={styles.other}>
      <h3>使う機器を選ぶ</h3>
      <ol>
        <li>
          ご自分の機器の IP アドレスを調べる。見つかったアドレスは、collector
          の表示の「addresses=」にあります。どれがご自分のものかは、ルーターの画面などで確かめられます
        </li>
        <li>collector を Ctrl-C で止める</li>
        <li>
          同じウィンドウで <code>export DEVICE_IP=192.168.1.20</code>{' '}
          を実行する（アドレスは例です。調べたものに替えてください）
        </li>
        <li>続けて、collector を動かすコマンドをもう一度実行する</li>
      </ol>
      <p>
        見つかると、型番と製造番号が表示されます。違う機器だったときは、外してからやり直せます。
      </p>
    </div>
  );
}
