import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import {
  type Credential,
  type IssuedCredential,
  type Site,
  type SiteSettings,
  take,
} from '../api/client';
import { dateIn, formatFullDay, formatMoment } from '../format';
import { Notice } from '../present/Notice';
import { useSession } from '../session/context';
import { Fold } from '../ui/Fold';
import { Page } from '../ui/Page';
import { Group } from '../ui/Rows';
import { Section } from '../ui/Section';
import { Confirm } from './Confirm';
import { useDone } from './Done';
import { NameForm } from './NameForm';
import { PROBLEMS } from './progress';
import { RunCollector } from './RunCollector';
import styles from './Settings.module.css';
import { backTo } from './SettingsFrame';
import { useIssued } from './useIssued';

interface Props {
  settings: SiteSettings;
  updatedAt: number;
  now: number;
}

/** 「コレクター」 in the settings: the credentials, and how to run a collector with one of them. */
export function Collectors({ settings, updatedAt, now }: Props) {
  const { site, credentials, refused_connection } = settings;
  const queries = useQueryClient();
  const queryKey = ['settings', site.id];
  const { token, isRevoked, keep } = useIssued(queryKey, credentials, updatedAt);
  const { done, say, sayIssued } = useDone(isRevoked);
  const refresh = () => void queries.invalidateQueries({ queryKey });
  const finish = (text: string) => {
    say(text);
    refresh();
  };
  // No problem while another one works.
  const isOnline = credentials.some(({ connection }) => connection === 'online');
  const refusal = isOnline ? null : refused_connection;
  return (
    <Page title="コレクター" of={site.name} back={backTo(site)}>
      <p>
        コレクターは、住まいの中で蓄電システムの値を読み取って、このサーバーに送るプログラムです。認証情報は、コレクターごとに一つ必要です。
      </p>
      <div className={styles.notices}>
        {done}
        {/* Right here, where somebody on a phone is after it has been issued. */}
        {token !== null && (
          <Section key={token}>
            <RunCollector siteId={site.id} token={token} />
          </Section>
        )}
        <p role="status" className={styles.quiet}>
          {isRevoked && '先ほど発行した認証情報は失効しました。'}
        </p>
        <Notice
          kind="warning"
          text={refusal && PROBLEMS[refusal.reason]}
          asOf={refusal && formatMoment(refusal.at, site.timezone, now)}
        />
      </div>
      {credentials.length === 0 ? (
        <Section title="認証情報">
          <p>有効な認証情報はありません。</p>
        </Section>
      ) : (
        <Group title="認証情報">
          {credentials.map((credential) => (
            <CredentialItem
              key={credential.id}
              credential={credential}
              site={site}
              now={now}
              onDone={finish}
            />
          ))}
        </Group>
      )}
      <Section title="認証情報を追加">
        <IssueForm
          site={site}
          onIssued={async (issued) => {
            await keep(issued);
            sayIssued('認証情報を発行しました。次の手順でコレクターを動かしてください。');
            refresh();
          }}
        />
      </Section>
      {token === null && (
        <Fold title="コレクターを動かす手順">
          <RunCollector siteId={site.id} token={null} />
        </Fold>
      )}
    </Page>
  );
}

const CONNECTIONS: Record<Credential['connection'], string> = {
  online: '接続中',
  connecting: '接続待ち',
  offline: '未接続',
};

/** Of all of them together. One that works is enough. */
export function collectorState({ credentials }: SiteSettings): string {
  if (credentials.length === 0) return '認証情報なし';
  const used = credentials.filter(({ last_seen_at }) => last_seen_at !== null);
  if (used.length === 0) return '未使用';
  const best = (['online', 'connecting'] as const).find((state) =>
    used.some(({ connection }) => connection === state),
  );
  return CONNECTIONS[best ?? 'offline'];
}

interface ItemProps {
  credential: Credential;
  site: Site;
  now: number;
  onDone: (text: string) => void;
}

function CredentialItem({ credential, site, now, onDone }: ItemProps) {
  const { api } = useSession();
  const { id, name, connection, last_seen_at, created_at, version } = credential;
  const revoke = async () => {
    const path = { id: site.id, collector_id: id };
    await take(api.DELETE('/api/v1/sites/{id}/collectors/{collector_id}', { params: { path } }));
  };
  return (
    <li className={styles.entry}>
      <div>
        <h3>
          {name} <span className={styles.muted}>番号 {id}</span>
        </h3>
        <dl className={styles.facts}>
          <dt>状態</dt>
          <dd>{last_seen_at === null ? '未使用' : CONNECTIONS[connection]}</dd>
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
      </div>
      <Confirm
        title={`「${name}」（番号 ${id}）を失効させますか`}
        button="失効させる…"
        buttonLabel={`「${name}」（番号 ${id}）を失効させる`}
        labels={['失効させる', '失効させています…']}
        run={revoke}
        onDone={() => onDone(`認証情報「${name}」（番号 ${id}）を失効させました。`)}
        onVanish={() => onDone(`認証情報「${name}」（番号 ${id}）はすでに失効しています。`)}
      >
        <p>
          {connection === 'online'
            ? 'この認証情報を使っているコレクターはすぐに切断され、測定値が届かなくなります。'
            : 'この認証情報を使うコレクターは接続できなくなります。'}
          元には戻せません。もう一度つなぐには、新しい認証情報が必要です。これまでの測定値は残ります。
        </p>
      </Confirm>
    </li>
  );
}

interface FormProps {
  site: Site;
  onIssued: (issued: IssuedCredential) => Promise<void>;
}

function IssueForm({ site, onIssued }: FormProps) {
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
      hint="例：Raspberry Pi。どのコレクターで使うものか、見分けるための名前です。"
      labels={['認証情報を発行', '発行しています…']}
      doubt="一覧に新しい認証情報が増えていても、その内容は表示できません。失効させてから、発行し直してください。"
      save={save}
    />
  );
}
