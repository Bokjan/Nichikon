import { type SiteSettings, take } from '../api/client';
import { withUnit } from '../format';
import { useSession } from '../session/context';
import { Confirm } from './Confirm';
import { dataDir } from './command';
import styles from './Settings.module.css';

/** For a home that has a device, and for one that has none. */
const CHANGE = {
  title: 'この機器に切り替えますか',
  button: 'この機器に切り替える…',
  labels: ['この機器に切り替える', '切り替えています…'],
} as const;
const ADD = {
  title: 'この機器を登録しますか',
  button: 'この機器を登録する…',
  labels: ['この機器を登録する', '登録しています…'],
} as const;

interface Props {
  settings: SiteSettings;
  /** After a change of the device, or if there is nothing to change any more. */
  onDone: (text: string) => void;
}

/** What both screens say if the question has gone before it was answered. */
export const DEVICE_CHANGED = '機器の状態が変わりました。画面を確認してください。';

/** The device that a collector has found instead of that of the home, and how to have it registered. */
export function OtherDevice({ settings, onDone }: Props) {
  const { api } = useSession();
  const { site, device, other_device: other } = settings;
  if (!other) return null;
  const register = async () => {
    const params = { path: { id: site.id } };
    const body = { key: other.key, replaces: device?.id ?? null };
    await take(api.POST('/api/v1/sites/{id}/devices', { params, body }));
  };
  // Only a second one makes it necessary to tell them apart.
  const found = device ? '見つかった機器の' : '';
  const facts = (
    <dl className={styles.facts}>
      <dt>{found}型番</dt>
      <dd>{other.product_code ?? '不明'}</dd>
      <dt>{found}製造番号</dt>
      <dd>{other.serial_number ?? '不明'}</dd>
      {device && (
        <>
          <dt>登録中の機器の製造番号</dt>
          <dd>{device.serial_number ?? '不明'}</dd>
        </>
      )}
    </dl>
  );
  const texts = device ? CHANGE : ADD;
  return (
    <div className={styles.other}>
      <h3>collector が見つけた機器</h3>
      {facts}
      {other.registration === 'possible' && (
        <div>
          <Confirm
            // Whoever has read about one device must not agree to another.
            key={`${other.key} ${device?.id}`}
            {...texts}
            run={register}
            onDone={() =>
              onDone(
                `機器を登録しました。ふつうは数分以内に、測定値が届き始めます（長くても ${withUnit(15, '分')}ほど）。`,
              )
            }
            onVanish={() => onDone(DEVICE_CHANGED)}
          >
            {facts}
            {other.serial_number === null ? (
              <p>
                製造番号を読み取れませんでした。型番だけでは、よその同じ型の機器と区別できません。確認するには、ご自分の機器をネットワークから外して、collector
                を再起動してください。数分たってもここに表示されていれば、よその機器です。
              </p>
            ) : (
              <p>
                本体や書類に書かれた製造番号と比べて、ご自分の機器か確認してください。同じネットワークにある、よその機器が見つかることもあります。
              </p>
            )}
            <p>
              複数見つかった場合も、ここに表示されるのは一台だけです。ご自分の機器でなければ、登録せずに
              collector を Ctrl-C で止め、環境変数 DEVICE_IP にご自分の機器の IP
              アドレスを設定してから、再起動してください。
            </p>
            <ul>
              <li>これまでの測定値はすべて残り、履歴もそのまま続きます。</li>
              <li>登録するまでの、測定できなかった間の電力量は、履歴に入りません。</li>
              {device && <li>元の機器は登録から外れ、別の住まいに登録できるようになります。</li>}
              <li>変わるのは、collector が読み取る機器だけです。機器の設定は変わりません。</li>
            </ul>
          </Confirm>
        </div>
      )}
      {other.registration === 'possible' && other.was_registered && !device && (
        <p className={styles.muted}>
          ご自分の機器をつないでいるのに見つからない場合は、collector
          が古い可能性があります。collector
          を止めて、新しいバージョンに更新するか、データフォルダー（手順どおりなら、ホームフォルダーの{' '}
          {dataDir(site.id)}）にある device.json を削除してから、再起動してください。
        </p>
      )}
      {other.registration === 'by_hand' && (
        <>
          <p>
            機器を交換した場合は、collector
            を新しいバージョンに更新して再起動すると、ここで切り替えられます。更新しない場合は、次の手順で進めてください。
          </p>
          <ol>
            <li>collector を止める</li>
            <li>
              collector のデータフォルダー（手順どおりなら、ホームフォルダーの {dataDir(site.id)}
              ）にある device.json を削除する
            </li>
            <li>新しい機器がネットワークにつながった状態で、collector を起動する</li>
            <li>ここに「{texts.labels[0]}」が表示されたら押す</li>
          </ol>
        </>
      )}
    </div>
  );
}
