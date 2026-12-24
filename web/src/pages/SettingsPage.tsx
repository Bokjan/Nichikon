import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Link } from 'react-router';
import {
  type Credential,
  type IssuedCredential,
  type Site,
  type SiteSettings,
  take,
} from '../api/client';
import { dateIn, formatFullDay, formatMoment } from '../format';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import { Notice } from '../present/Notice';
import { useSession } from '../session/context';
import { Confirm } from '../settings/Confirm';
import { dataDir } from '../settings/command';
import { useDone } from '../settings/Done';
import { NameForm } from '../settings/NameForm';
import { DEVICE_CHANGED, OtherDevice } from '../settings/OtherDevice';
import { deviceProblem, PROBLEMS, type Problem } from '../settings/progress';
import { RunCollector } from '../settings/RunCollector';
import styles from '../settings/Settings.module.css';
import { SettingsFrame } from '../settings/SettingsFrame';
import { useIssued } from '../settings/useIssued';
import page from './AccountPage.module.css';
import { Heading } from './Heading';

const INTERVAL_MS = 5000;

/** 「設定」 of a home, for its owner. */
export function SettingsPage() {
  return (
    <SettingsFrame intervalMs={INTERVAL_MS}>
      {(settings, updatedAt) => <Settings settings={settings} updatedAt={updatedAt} />}
    </SettingsFrame>
  );
}

interface SettingsProps {
  settings: SiteSettings;
  updatedAt: number;
}

function Settings({ settings, updatedAt }: SettingsProps) {
  const { site, credentials, has_reading } = settings;
  const { clock } = useSession();
  const now = useMinute(clock, useVisible());
  const queries = useQueryClient();
  const { done, say } = useDone();
  const { token, isRevoked, keep } = useIssued(settings, updatedAt);
  const finish = (text: string) => {
    say(text);
    void queries.invalidateQueries({ queryKey: ['settings', site.id] });
  };
  const problem = problemOf(settings);
  return (
    <div className={styles.page}>
      <Heading title={`${site.name}の設定`} className={page.title} />
      <div className={styles.notices}>
        {done}
        {/* Right here, where somebody on a phone is after it has been issued. */}
        {token !== null && <RunCollector key={token} siteId={site.id} token={token} />}
        <p role="status" className={styles.quiet}>
          {isRevoked && '発行した認証情報は失効したため、表示を消しました。'}
        </p>
        {/* It leads away, and the credential would be lost. */}
        {!has_reading && token === null && (
          <p>
            まだ測定値がありません。
            <Link to="setup" className={page.back}>
              準備の手順を続ける
            </Link>
          </p>
        )}
        <Notice
          kind="warning"
          text={problem && PROBLEMS[problem]}
          asOf={
            settings.refused_connection && problem === settings.refused_connection.reason
              ? formatMoment(settings.refused_connection.at, site.timezone, now)
              : null
          }
        />
      </div>
      <Name site={site} onDone={finish} />
      <Device settings={settings} now={now} onDone={finish} />
      <section className={styles.section} aria-labelledby="credentials">
        <h2 id="credentials">collector の認証情報</h2>
        <p>
          collector は、家の中で値を読んで送るプログラムです。認証情報は、collector
          ごとに一つ使います。
        </p>
        {credentials.length === 0 ? (
          <p>有効な認証情報はありません。</p>
        ) : (
          <ul className={styles.credentials}>
            {credentials.map((credential) => (
              <CredentialItem
                key={credential.id}
                credential={credential}
                site={site}
                now={now}
                onDone={finish}
              />
            ))}
          </ul>
        )}
        <IssueForm
          site={site}
          onIssued={async (issued) => {
            await keep(issued);
            finish('認証情報を発行しました。次の手順で collector を動かしてください。');
          }}
        />
        {token === null && (
          <details className={styles.help}>
            <summary>collector を動かす手順</summary>
            <RunCollector siteId={site.id} token={null} />
          </details>
        )}
      </section>
    </div>
  );
}

/** What is wrong right now. A refusal is no problem while another collector works. */
function problemOf(settings: SiteSettings): Problem | null {
  const isOnline = settings.credentials.some(({ connection }) => connection === 'online');
  const refusal = isOnline ? null : settings.refused_connection;
  return deviceProblem(settings) ?? refusal?.reason ?? null;
}

function Name({ site, onDone }: { site: Site; onDone: (text: string) => void }) {
  const { api } = useSession();
  const queries = useQueryClient();
  const save = async (name: string) => {
    const path = { id: site.id };
    const renamed = await take(
      api.PATCH('/api/v1/sites/{id}', { params: { path }, body: { name } }),
    );
    await queries.cancelQueries({ queryKey: ['sites'] });
    queries.setQueryData<Site[]>(['sites'], (sites) =>
      sites?.map((other) => (other.id === site.id ? renamed : other)),
    );
    onDone(`名前を「${renamed.name}」に変更しました。`);
  };
  return (
    <section className={styles.section} aria-labelledby="name">
      <h2 id="name">名前</h2>
      <NameForm
        // A new name from elsewhere replaces what is in the field.
        key={site.name}
        label="家の名前"
        hint="家を見られる人全員に表示されます。"
        initial={site.name}
        labels={['名前を変更', '変更しています…']}
        save={save}
      />
      <p className={styles.muted}>
        タイムゾーン：{site.timezone}（1&nbsp;日の区切りに使っているため、変更できません）
      </p>
    </section>
  );
}

interface DeviceProps {
  settings: SiteSettings;
  now: number;
  onDone: (text: string) => void;
}

function Device({ settings, now, onDone }: DeviceProps) {
  const { api } = useSession();
  const { site, device, credentials } = settings;
  const state = deviceState(settings);
  const isChanging = device !== null && state === CHANGING;
  const isConnected = credentials.some(({ connection }) => connection === 'online');
  const seen = credentials
    .map(({ last_seen_at }) => last_seen_at ?? '')
    .sort()
    .at(-1);
  const release = async () => {
    if (!device) return;
    const path = { id: site.id, device_id: device.id };
    await take(api.DELETE('/api/v1/sites/{id}/devices/{device_id}', { params: { path } }));
  };
  return (
    <section className={styles.section} aria-labelledby="device">
      <h2 id="device">蓄電システム</h2>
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
          <div>
            <Confirm
              key={device.id}
              title="蓄電システムを外しますか"
              button="機器を外す…"
              labels={['この機器を外す', '外しています…']}
              obstacle={
                isConnected
                  ? 'collector がつながっています。止めると、ここで外せるようになります。'
                  : null
              }
              run={release}
              onDone={() =>
                onDone(
                  '蓄電システムを外しました。次に collector が見つけた機器が、この家に登録されます。',
                )
              }
              onVanish={() => onDone(DEVICE_CHANGED)}
            >
              <p>
                機器を別の家へ移すときや、手放すときに使います。これまでの測定値は、すべて残ります。
              </p>
              <p>
                交換したときは、外す必要はありません。新しい機器をネットワークにつないで、collector
                を動かしておいてください。見つかると、この画面で切り替えられます。
              </p>
              <p>次の順に進めてください。</p>
              <ol>
                <li>collector を止める（止められないときは、認証情報を失効させる）</li>
                <li>下のボタンで、今の機器を外す</li>
                <li>
                  この家で測定を続けるなら、次の機器がネットワークにつながってから、collector
                  を起動する。元の機器が同じネットワークに残っていると、もう一度登録されます
                </li>
              </ol>
            </Confirm>
          </div>
        </>
      ) : (
        <p>まだ登録されていません。collector が見つけた機器が、自動で登録されます。</p>
      )}
      <OtherDevice settings={settings} onDone={onDone} />
      {isChanging && (
        <p className={styles.muted}>
          数分たっても変わらないときは、collector
          を止め、データ用のフォルダー（案内のとおりなら、ホームフォルダーの {dataDir(site.id)}
          ）にある device.json を削除してから、起動し直してください。
        </p>
      )}
    </section>
  );
}

const CHANGING = 'collector が新しい機器に切り替わるのを待っています';

/** The collector that is connected knows best. Without one, nobody knows. */
function deviceState({ credentials, other_device }: SiteSettings): string {
  const online = credentials.filter(({ connection }) => connection === 'online');
  if (online.length === 0) return '不明（collector がつながっていません）';
  if (online.some(({ device }) => device === 'found')) return '応答しています';
  if (online.some(({ device }) => device === 'other_device_found')) {
    // What it has found is that of the home by now, but it still waits for the former one.
    return other_device ? '応答せず、別の機器が見つかりました' : CHANGING;
  }
  return online.some(({ device }) => device === 'not_found') ? '応答していません' : '探しています';
}

const CONNECTIONS: Record<Credential['connection'], string> = {
  online: '接続中',
  connecting: '接続を待っています',
  offline: '切断',
};

interface CredentialProps {
  credential: Credential;
  site: Site;
  now: number;
  onDone: (text: string) => void;
}

function CredentialItem({ credential, site, now, onDone }: CredentialProps) {
  const { api } = useSession();
  const { id, name, connection, last_seen_at, created_at, version } = credential;
  const revoke = async () => {
    const path = { id: site.id, collector_id: id };
    await take(api.DELETE('/api/v1/sites/{id}/collectors/{collector_id}', { params: { path } }));
  };
  return (
    <li className={styles.credential}>
      <h3>
        {name} <span className={styles.muted}>番号 {id}</span>
      </h3>
      <dl className={styles.facts}>
        <dt>状態</dt>
        <dd>{last_seen_at === null ? 'まだ使われていません' : CONNECTIONS[connection]}</dd>
        {last_seen_at !== null && (
          <>
            <dt>最後の接続</dt>
            <dd>{formatMoment(last_seen_at, site.timezone, now)}</dd>
          </>
        )}
        {version !== null && (
          <>
            <dt>バージョン</dt>
            <dd>{version}</dd>
          </>
        )}
        <dt>発行日</dt>
        <dd>{formatFullDay(dateIn(created_at, site.timezone))}</dd>
      </dl>
      <Confirm
        title={`「${name}」（番号 ${id}）を失効させますか`}
        button="失効させる…"
        buttonLabel={`「${name}」（番号 ${id}）を失効させる`}
        labels={['失効させる', '失効させています…']}
        run={revoke}
        onDone={() => onDone(`認証情報「${name}」（番号 ${id}）を失効させました。`)}
        onVanish={() => onDone(`認証情報「${name}」（番号 ${id}）は、もう失効しています。`)}
      >
        <p>
          {connection === 'online'
            ? 'この認証情報を使っている collector は、すぐに切断され、測定値が届かなくなります。'
            : 'この認証情報を使う collector は、接続できなくなります。'}
          元には戻せません。もう一度つなぐには、新しい認証情報を発行します。これまでの測定値は残ります。
        </p>
      </Confirm>
    </li>
  );
}

function IssueForm({
  site,
  onIssued,
}: {
  site: Site;
  onIssued: (issued: IssuedCredential) => Promise<void>;
}) {
  const { api } = useSession();
  // Begins anew after each, with an empty field.
  const [count, setCount] = useState(0);
  const save = async (name: string) => {
    const path = { id: site.id };
    const issued = await take(
      api.POST('/api/v1/sites/{id}/collectors', { params: { path }, body: { name } }),
    );
    setCount(count + 1);
    await onIssued(issued);
  };
  return (
    <NameForm
      key={count}
      label="新しい認証情報の名前"
      hint="例：Raspberry Pi。どの collector のものかを見分けるために使います。"
      labels={['認証情報を発行', '発行しています…']}
      doubt="発行できていても、認証情報はもう表示できません。一覧に増えていたら失効させて、発行し直してください。"
      save={save}
    />
  );
}
