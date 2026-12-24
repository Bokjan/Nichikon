import type { ReactNode } from 'react';
import { type Device, type Site, take } from '../api/client';
import { useSession } from '../session/context';
import { Confirm } from './Confirm';
import { DEVICE_CHANGED } from './OtherDevice';
import styles from './Settings.module.css';

interface Props {
  site: Site;
  device: Device;
  button: string;
  onDone: (text: string) => void;
}

/** A button that takes the device away from the home. */
export function ReleaseDevice({ site, device, button, onDone }: Props): ReactNode {
  const { api } = useSession();
  const release = async () => {
    const path = { id: site.id, device_id: device.id };
    await take(api.DELETE('/api/v1/sites/{id}/devices/{device_id}', { params: { path } }));
  };
  return (
    <Confirm
      key={device.id}
      title="蓄電システムを外しますか"
      button={button}
      labels={['この機器を外す', '外しています…']}
      run={release}
      onDone={() =>
        onDone(
          '蓄電システムを外しました。コレクターがほかの機器を探し、見つかるとここに表示されます。',
        )
      }
      onVanish={() => onDone(DEVICE_CHANGED)}
    >
      {/* First, because most of those who come here have a new device. How that goes is beside the button. */}
      <p className={styles.important}>
        機器を交換した場合は、外す必要はありません。新しい機器が見つかると、設定で切り替えられます。
      </p>
      <p>
        違う機器だったときや、機器を別の住まいに移すとき、手放すときに使います。これまでの測定値はすべて残ります。違う機器だった場合も、その測定値は履歴から消えません。
      </p>
      <p>
        外すと、この機器の値は記録されなくなり、コレクターがほかの機器を探します。見つかった機器は自動では登録されないため、確認してから登録してください。
      </p>
    </Confirm>
  );
}
