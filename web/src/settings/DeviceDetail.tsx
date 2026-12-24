import { useQueryClient } from '@tanstack/react-query';
import type { SiteSettings } from '../api/client';
import { dateIn, formatFullDay, formatMoment, withUnit } from '../format';
import { Notice } from '../present/Notice';
import { Fold } from '../ui/Fold';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';
import { dataDir } from './command';
import { useDone } from './Done';
import { OtherDevice } from './OtherDevice';
import { deviceProblem, PROBLEMS } from './progress';
import { ReleaseDevice } from './ReleaseDevice';
import styles from './Settings.module.css';
import { backTo } from './SettingsFrame';
import { SeveralDevices } from './SeveralDevices';

/** 「蓄電システム」 in the settings: the device, and what a collector has found instead of it. */
export function DeviceDetail({ settings, now }: { settings: SiteSettings; now: number }) {
  const { site, device, had_device, credentials, other_device } = settings;
  const queries = useQueryClient();
  const { done, say } = useDone();
  const finish = (text: string) => {
    say(text);
    void queries.invalidateQueries({ queryKey: ['settings', site.id] });
  };
  const problem = deviceProblem(settings);
  const state = deviceState(settings);
  const seen = credentials
    .map(({ last_seen_at }) => last_seen_at ?? '')
    .sort()
    .at(-1);
  return (
    <Page title="蓄電システム" of={site.name} back={backTo(site)}>
      <div className={styles.notices}>
        {done}
        <Notice kind="warning" text={problem && PROBLEMS[problem]} />
      </div>
      {/* The question that only the owner can answer comes first. */}
      {other_device && (
        <Section title="コレクターが見つけた機器">
          <OtherDevice settings={settings} onDone={finish} />
        </Section>
      )}
      {problem === 'several_devices' && (
        <Section title="使う機器を選ぶ">
          <SeveralDevices />
        </Section>
      )}
      <Section title="登録中の機器">
        {device ? (
          <>
            <dl className={styles.facts}>
              <dt>状態</dt>
              <dd>{state}</dd>
              <dt>型番</dt>
              <dd>{device.product_code ?? '不明'}</dd>
              <dt>製造番号</dt>
              <dd>{device.serial_number ?? '不明'}</dd>
              <dt>登録日</dt>
              <dd>{formatFullDay(dateIn(device.bound_at, site.timezone))}</dd>
              {seen && (
                <>
                  <dt>最後の通信</dt>
                  <dd>{formatMoment(seen, site.timezone, now)}</dd>
                </>
              )}
            </dl>
            {state === CHANGING && (
              <p className={styles.muted}>
                数分たっても切り替わらない場合は、コレクターを止めて、データフォルダー（手順どおりなら、ホームフォルダーの{' '}
                {dataDir(site.id)}）にある device.json を削除してから、再起動してください。
              </p>
            )}
            <div>
              <ReleaseDevice site={site} device={device} button="機器を外す…" onDone={finish} />
            </div>
          </>
        ) : (
          <p>
            まだ登録されていません。
            {had_device
              ? 'コレクターが機器を見つけたら、確認して登録してください。'
              : 'コレクターが最初に見つけた機器が自動で登録されます。'}
          </p>
        )}
      </Section>
      {device && !other_device && (
        // Open for whoever may be here because of that.
        <Fold key={state} title="機器を交換したとき" isOpen={state === MISSING}>
          <p>
            新しい機器をネットワークにつないで、コレクターを動かしておいてください。見つかると、ここで切り替えられます。見つかるまで最長{' '}
            {withUnit(1, '時間')}
            ほどかかります。すぐに探すには、コレクターを再起動してください。元の機器を先に外す必要はありません。
          </p>
        </Fold>
      )}
    </Page>
  );
}

const MISSING = '応答なし';
const CHANGING = '新しい機器への切り替え待ち';

/** The collector that is connected knows best. Without one, nobody knows. */
export function deviceState({ credentials, other_device }: SiteSettings): string {
  const online = credentials.filter(({ connection }) => connection === 'online');
  if (online.length === 0) return '不明（コレクターが未接続）';
  if (online.some(({ device }) => device === 'found')) return '通信中';
  if (online.some(({ device }) => device === 'other_device_found')) {
    // What it has found is that of the home by now, but it still waits for the former one.
    return other_device ? '応答なし（別の機器が見つかりました）' : CHANGING;
  }
  return online.some(({ device }) => device === 'not_found') ? MISSING : '探しています';
}
