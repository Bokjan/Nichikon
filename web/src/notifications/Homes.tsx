import type { Site, SiteNotifications } from '../api/client';
import { messageFor } from '../api/messages';
import { person, withUnit } from '../format';
import { useSites } from '../layout/Layout';
import { isAmbiguous } from '../layout/sites';
import styles from '../settings/Settings.module.css';
import { Group } from '../ui/Rows';
import { Section } from '../ui/Section';
import { Switch } from '../ui/Switch';
import ui from '../ui/ui.module.css';
import own from './Notifications.module.css';
import { useWishes } from './useWishes';

interface Words {
  readonly label: string;
  readonly remark: string;
}

/**
 * All kinds, in the order in which they are shown. In the words of 「お知らせ」, and as the notifications themselves
 * begin.
 */
const KINDS: Record<keyof SiteNotifications, Words> = {
  fault: {
    label: '機器に異常が発生したとき',
    remark: '蓄電システムが異常を報告した場合に通知します',
  },
  islanded: {
    label: '自立運転に切り替わったとき',
    remark: '停電などのときの、電力会社からの電気を使わない運転です',
  },
  collector_offline: {
    label: 'コレクターと通信できないとき',
    remark: `${withUnit(10, '分以上')}続いた場合に通知します`,
  },
  device_not_found: {
    label: '蓄電システムが応答しないとき',
    remark: `${withUnit(10, '分以上')}続いた場合に通知します`,
  },
};
const KEYS = Object.keys(KINDS) as (keyof SiteNotifications)[];

/** Of what the user wants to be notified, for each home that they can see. */
export function Homes() {
  const sites = useSites();
  if (sites.length === 0) {
    return (
      <Section>
        <p>
          まだ住まいがありません。住まいを追加するか、招待を受けて参加すると、ここで通知の内容を選べます。
        </p>
      </Section>
    );
  }
  return sites.map((site) => <Home key={site.id} site={site} sites={sites} />);
}

function Home({ site, sites }: { site: Site; sites: readonly Site[] }) {
  const { saved, shown, saving, error, refetch, change } = useWishes(site.id);
  const owner = site.shared_by !== null && isAmbiguous(site, sites) ? person(site.shared_by) : null;
  const isUnclear = saving.kind === 'unclear';
  return (
    <Group title={owner ? `${site.name}（${owner}）` : site.name} level={3}>
      {/* An owner has everything on at first. */}
      {site.role === 'viewer' && (
        <li className={styles.entry}>
          <p className={styles.muted}>
            共有されている住まいの通知は、最初はすべてオフです。受け取りたいものをオンにしてください。
          </p>
        </li>
      )}
      {shown &&
        KEYS.map((key) => (
          <li key={key}>
            <Switch
              {...KINDS[key]}
              isOn={shown[key]}
              pending={isUnclear ? '確認中' : shown[key] !== saved?.[key] ? '保存中' : undefined}
              isDisabled={isUnclear}
              onChange={(isOn) => change({ [key]: isOn })}
            />
          </li>
        ))}
      {!shown && !error && (
        <li className={styles.entry}>
          <p className={styles.muted}>読み込んでいます…</p>
        </li>
      )}
      <li className={`${styles.entry} ${own.quiet}`}>
        <div>
          <p role="alert" className={ui.error}>
            {saving.kind === 'unclear' &&
              `変更を保存できたか、確認できていません。${messageFor(saving.error)}つながると自動で確認します。`}
            {saving.kind === 'failed' && `変更を保存できませんでした。${messageFor(saving.error)}`}
            {saving.kind === 'done' &&
              error &&
              `${shown ? '最新の設定を確認できません。' : '設定を表示できません。'}${messageFor(error)}`}
          </p>
        </div>
        {!shown && error && (
          <button type="button" className={ui.action} onClick={() => void refetch()}>
            もう一度試す
          </button>
        )}
      </li>
    </Group>
  );
}
