import { type SiteSettings, take } from '../api/client';
import { withUnit } from '../format';
import { useSession } from '../session/context';
import { Confirm } from './Confirm';
import { dataDir } from './command';
import styles from './Settings.module.css';

interface Props {
  settings: SiteSettings;
  /** After a change of the device, or if there is nothing to change any more. */
  onDone: (text: string) => void;
}

/** What both screens say if the question has gone before it was answered. */
export const DEVICE_CHANGED =
  '見つかった機器か、登録されている機器が変わりました。今の状態を確かめてください。';

/** The device that a collector has found instead of that of the home, and how to change to it. */
export function OtherDevice({ settings, onDone }: Props) {
  const { api } = useSession();
  const { site, device, other_device: other } = settings;
  if (!other) return null;
  const register = async () => {
    const params = { path: { id: site.id } };
    const body = { key: other.key, replaces: device?.id ?? null };
    await take(api.POST('/api/v1/sites/{id}/devices', { params, body }));
  };
  const facts = (
    <dl className={styles.facts}>
      <dt>見つかった機器の型番</dt>
      <dd>{other.product_code ?? '不明'}</dd>
      <dt>見つかった機器の製造番号</dt>
      <dd>{other.serial_number ?? '不明'}</dd>
      {device && (
        <>
          <dt>今の登録の製造番号</dt>
          <dd>{device.serial_number ?? '不明'}</dd>
        </>
      )}
    </dl>
  );
  return (
    <div className={styles.other}>
      <h3>collector が見つけた別の機器</h3>
      {facts}
      {other.registration === 'possible' && (
        <div>
          <Confirm
            // Whoever has read about one device must not agree to another.
            key={`${other.key} ${device?.id}`}
            title="この機器に切り替えますか"
            button="新しい機器に切り替える…"
            labels={['新しい機器に切り替える', '切り替えています…']}
            run={register}
            onDone={() =>
              onDone(
                `新しい機器を登録しました。測定値は、ふつう数分以内に届き始めます（長くても ${withUnit(15, '分')}ほど）。`,
              )
            }
            onVanish={() => onDone(DEVICE_CHANGED)}
          >
            {facts}
            <p>
              ご自分の機器であることを、本体や書類に書かれた製造番号と比べて確かめてください。同じネットワークにある、よその機器が見つかることもあります。
            </p>
            <ul>
              <li>これまでの測定値は、すべて残ります。履歴もそのまま続きます。</li>
              <li>切り替えるまでの、測れなかった間の電力量は、履歴に入りません。</li>
              {device && (
                <li>元の機器は、この家の登録から外れます。よその家に登録できるようになります。</li>
              )}
              <li>collector が読み取る機器を変えるだけです。機器の設定は変わりません。</li>
            </ul>
          </Confirm>
        </div>
      )}
      {other.registration === 'by_hand' && (
        <>
          <p>
            機器を交換したときは、collector
            を新しい版に更新して起動し直すと、ここで切り替えられます。更新しないときは、次の順に進めてください。
          </p>
          <ol>
            <li>collector を止める</li>
            <li>
              collector のデータ用のフォルダー（案内のとおりなら、ホームフォルダーの{' '}
              {dataDir(site.id)}）にある device.json を削除する
            </li>
            <li>新しい機器がネットワークにつながった状態で、collector を起動する</li>
            <li>ここに「新しい機器に切り替える」が表示されたら、それを押す</li>
          </ol>
        </>
      )}
    </div>
  );
}
