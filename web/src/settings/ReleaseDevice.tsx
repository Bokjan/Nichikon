import type { ReactNode } from 'react';
import { type Device, type Site, take } from '../api/client';
import { withUnit } from '../format';
import { useSession } from '../session/context';
import { Confirm } from './Confirm';
import { DEVICE_CHANGED } from './OtherDevice';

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
          '蓄電システムを外しました。collector が、ほかの機器を探します。見つかると、ここに表示されます。',
        )
      }
      onVanish={() => onDone(DEVICE_CHANGED)}
    >
      <p>
        ご自分の機器ではなかったときや、機器を別の家へ移すとき、手放すときに使います。これまでの測定値は、すべて残ります。ご自分の機器ではなかったときも、その機器の測定値は履歴から消えません。
      </p>
      <p>
        外すと、この機器の値は記録されなくなり、collector
        がほかの機器を探します。次の機器は、自動では登録しません。見つかると表示されるので、確かめてから登録してください。
      </p>
      <p>
        交換したときは、外す必要はありません。新しい機器をネットワークにつないで、collector
        を動かしておいてください。見つかると、設定で切り替えられます。見つかるまで、最長{' '}
        {withUnit(1, '時間')}ほどかかります。すぐに探すには、collector を起動し直してください。
      </p>
    </Confirm>
  );
}
