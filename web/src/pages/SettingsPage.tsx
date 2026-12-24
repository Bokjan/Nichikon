import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router';
import { type Credential, type Site, type SiteSettings, take } from '../api/client';
import { dateIn, formatFullDay, formatMoment } from '../format';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import { Notice } from '../present/Notice';
import { useSession } from '../session/context';
import { Confirm } from '../settings/Confirm';
import { dataDir } from '../settings/command';
import { NameForm } from '../settings/NameForm';
import { PROBLEMS, type Problem } from '../settings/progress';
import { RunCollector } from '../settings/RunCollector';
import styles from '../settings/Settings.module.css';
import { SettingsFrame } from '../settings/SettingsFrame';
import page from './AccountPage.module.css';
import { Heading } from './Heading';

const INTERVAL_MS = 5000;

/** 「設定」 of a home, for its owner. */
export function SettingsPage() {
  return (
    <SettingsFrame intervalMs={INTERVAL_MS}>
      {(settings) => <Settings settings={settings} />}
    </SettingsFrame>
  );
}

function Settings({ settings }: { settings: SiteSettings }) {
  const { site, credentials, has_reading } = settings;
  const { clock } = useSession();
  const now = useMinute(clock, useVisible());
  const queries = useQueryClient();
  /** What has just been done. The number makes the same thing done twice a new one. */
  const [done, setDone] = useState({ text: '', count: 0 });
  const [token, setToken] = useState<string | null>(null);
  const finish = (text: string) => {
    setDone(({ count }) => ({ text, count: count + 1 }));
    void queries.invalidateQueries({ queryKey: ['settings', site.id] });
  };
  const problem = problemOf(settings);
  return (
    <div className={styles.page}>
      <Heading title={`${site.name}の設定`} className={page.title} />
      <div className={styles.notices}>
        <Done key={done.count} text={done.text} />
        {!has_reading && (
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
          onIssued={(token) => {
            setToken(token);
            finish('認証情報を発行しました。collector を動かす手順は、この下にあります。');
          }}
        />
        {token !== null && <RunCollector key={token} siteId={site.id} token={token} />}
      </section>
    </div>
  );
}

/** What is wrong right now. A refusal is no problem while another collector works. */
function problemOf({
  credentials,
  refused_device,
  refused_connection,
}: SiteSettings): Problem | null {
  if (refused_device === 'other_site') return 'device_of_other_site';
  if (refused_device === 'other_device') return 'device_of_this_site_differs';
  const online = credentials.filter(({ connection }) => connection === 'online');
  if (online.length === 0) return refused_connection?.reason ?? null;
  if (online.some(({ device }) => device === 'found')) return null;
  return online.some(({ device }) => device === 'other_device_found') ? 'different_device' : null;
}

/** Gets the focus, since what was used for it may be gone. Screen readers then read it. */
function Done({ text }: { text: string }) {
  const message = useRef<HTMLParagraphElement>(null);
  useEffect(() => message.current?.focus(), []);
  if (!text) return null;
  return (
    <p ref={message} tabIndex={-1} className={styles.done}>
      {text}
    </p>
  );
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
            <dd>{deviceState(credentials)}</dd>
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
              title="蓄電システムを外しますか"
              button="機器を交換する、外す…"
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
            >
              <p>
                これまでの測定値は、すべて残ります。次に見つかった機器が新しく登録され、履歴はそのまま続きます。交換の間に測れなかった分の電力量は、履歴に入りません。
              </p>
              <p>次の順に進めてください。</p>
              <ol>
                <li>collector を止める（止められないときは、認証情報を失効させる）</li>
                <li>
                  collector のデータ用のフォルダー（案内のとおりなら、ホームフォルダーの{' '}
                  {dataDir(site.id)}）にある device.json
                  を削除する。残っていると、元の機器が登録し直されます
                </li>
                <li>下のボタンで、今の機器を外す</li>
                <li>新しい機器がネットワークにつながったら、collector を起動する</li>
              </ol>
            </Confirm>
          </div>
        </>
      ) : (
        <p>まだ登録されていません。collector が見つけた機器が、自動で登録されます。</p>
      )}
    </section>
  );
}

/** The collector that is connected knows best. Without one, nobody knows. */
function deviceState(credentials: readonly Credential[]): string {
  const online = credentials.filter(({ connection }) => connection === 'online');
  if (online.length === 0) return '不明（collector がつながっていません）';
  if (online.some(({ device }) => device === 'found')) return '応答しています';
  if (online.some(({ device }) => device === 'other_device_found')) {
    return '応答せず、別の機器が見つかりました';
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

function IssueForm({ site, onIssued }: { site: Site; onIssued: (token: string) => void }) {
  const { api } = useSession();
  // Begins anew after each, with an empty field.
  const [count, setCount] = useState(0);
  const save = async (name: string) => {
    const path = { id: site.id };
    const issued = await take(
      api.POST('/api/v1/sites/{id}/collectors', { params: { path }, body: { name } }),
    );
    setCount(count + 1);
    onIssued(issued.token);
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
