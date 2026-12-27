import { useQueryClient } from '@tanstack/react-query';
import { type ReactNode, useState } from 'react';
import { Link, Navigate } from 'react-router';
import { type SiteSettings, take } from '../api/client';
import { messageFor } from '../api/messages';
import { withUnit } from '../format';
import { useSession } from '../session/context';
import { useDone } from '../settings/Done';
import { OtherDevice } from '../settings/OtherDevice';
import { PROBLEMS, progressOf, STEPS, type Step } from '../settings/progress';
import { ReleaseDevice } from '../settings/ReleaseDevice';
import { RunCollector } from '../settings/RunCollector';
import styles from '../settings/Settings.module.css';
import { backTo, SettingsFrame } from '../settings/SettingsFrame';
import { SeveralDevices } from '../settings/SeveralDevices';
import { useIssued } from '../settings/useIssued';
import entry from '../ui/Entry.module.css';
import { Fold } from '../ui/Fold';
import { CheckIcon } from '../ui/icons';
import { Notice } from '../ui/Notice';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';
import ui from '../ui/ui.module.css';
import { useAction } from '../ui/useAction';

/** Somebody is waiting for the next step. */
const INTERVAL_MS = 2000;

/** The steps from a new home to its first reading. Where it stands is known to the server alone. */
export function SetupPage() {
  return (
    <SettingsFrame intervalMs={INTERVAL_MS}>
      {(settings, updatedAt) => <Steps settings={settings} updatedAt={updatedAt} />}
    </SettingsFrame>
  );
}

const TITLES: Record<Step, string> = {
  credential: '認証情報を発行する',
  connection: 'コレクターを動かす',
  device: '蓄電システムを見つける',
  reading: '最初の測定値を受け取る',
};

/** Read out whenever it changes. */
const NOW: Record<Step, string> = {
  credential: '',
  connection: 'コレクターの接続を待っています。つながると自動で次に進みます。',
  device: 'コレクターがつながりました。蓄電システムを探しています。',
  reading: `蓄電システムが見つかりました。最初の測定値を待っています。ふつうは${withUnit(1, '分')}以内に届きます。`,
};

interface StepsProps {
  settings: SiteSettings;
  updatedAt: number;
}

function Steps({ settings, updatedAt }: StepsProps) {
  const { site, credentials, device } = settings;
  const { api } = useSession();
  const queries = useQueryClient();
  const issue = useAction();
  const { done, say } = useDone();
  const { token, isRevoked, keep } = useIssued(['settings', site.id], credentials, updatedAt);
  const { step, problem } = progressOf(settings);

  const refresh = () => queries.invalidateQueries({ queryKey: ['settings', site.id] });
  const finish = (text: string) => {
    say(text);
    void refresh();
  };
  // Whoever has seen the steps still has to compare the device, and that takes longer than a reading.
  const [wasDone] = useState(step === null);
  if (step === null && wasDone) return <Navigate to={`/sites/${site.id}`} replace />;

  const issueCredential = () =>
    issue
      .run(async () => {
        const path = { id: site.id };
        const body = { name: 'コレクター' };
        const issued = await take(
          api.POST('/api/v1/sites/{id}/collectors', { params: { path }, body }),
        );
        await keep(issued);
        // Nobody has the ones before that were never used. If this fails, they are in the settings.
        for (const { id, last_seen_at } of credentials) {
          if (last_seen_at !== null) continue;
          const path = { id: site.id, collector_id: id };
          await take(
            api.DELETE('/api/v1/sites/{id}/collectors/{collector_id}', { params: { path } }),
          );
        }
      })
      .finally(refresh);

  const issueError = (
    <p role="alert" className={ui.error}>
      {issue.error !== null && messageFor(issue.error)}
    </p>
  );
  const body: Partial<Record<Step, ReactNode>> = {
    credential: (
      <>
        <p>
          コレクターは、住まいの中で蓄電システムの値を読み取って、このサーバーに送るプログラムです。動かすには認証情報が必要です。この認証情報でできるのは、この住まいの測定値を送ることだけです。
        </p>
        <button
          type="button"
          className={`${ui.action} ${ui.primary}`}
          disabled={issue.isPending}
          onClick={() => void issueCredential()}
        >
          {issue.isPending ? '発行しています…' : '認証情報を発行'}
        </button>
        {issueError}
      </>
    ),
    connection: (
      <>
        <RunCollector token={token} />
        {token === null && (
          <>
            <p>
              認証情報が手元にない場合は、発行し直してください。未使用の古い認証情報は失効します。
            </p>
            <button
              type="button"
              className={ui.action}
              disabled={issue.isPending}
              onClick={() => void issueCredential()}
            >
              {issue.isPending ? '発行しています…' : '認証情報を発行し直す'}
            </button>
          </>
        )}
        {issueError}
      </>
    ),
    device:
      problem === 'several_devices' ? (
        <>
          <h3>使う機器を選ぶ</h3>
          <SeveralDevices />
        </>
      ) : (
        settings.other_device && (
          <>
            <h3>コレクターが見つけた機器</h3>
            <OtherDevice settings={settings} onDone={finish} />
          </>
        )
      ),
    reading: device && (
      <div className={styles.other}>
        <h3>ご自分の機器ですか</h3>
        <dl className={entry.facts}>
          <dt>型番</dt>
          <dd>{device.product_code ?? '不明'}</dd>
          <dt>製造番号</dt>
          <dd>{device.serial_number ?? '不明'}</dd>
        </dl>
        <p>
          同じネットワークにある、よその機器が見つかることもあります。本体や書類に書かれた製造番号と同じか確認してください。違う場合は、外すとほかの機器を探します。
        </p>
        <div>
          <ReleaseDevice site={site} device={device} button="違う機器なので外す…" onDone={finish} />
        </div>
      </div>
    ),
  };
  const position = step === null ? STEPS.length : STEPS.indexOf(step);
  return (
    <Page title={`${site.name}の準備`} back={backTo(site)}>
      {done}
      <p role="status" className={entry.quiet}>
        {step === null
          ? '最初の測定値が届きました。準備は完了です。'
          : // The notice says more.
            problem === null && NOW[step]}
      </p>
      {step === null && (
        <p>
          機器を確認してから、
          <Link to={`/sites/${site.id}`}>「現在」を開いてください</Link>。
        </p>
      )}
      <p role="status" className={entry.quiet}>
        {isRevoked &&
          '先ほど発行した認証情報は失効しました。ほかの画面で発行し直した場合は、そちらを使ってください。'}
      </p>
      <Notice kind="warning" text={problem && PROBLEMS[problem]} />
      <Section>
        <ol className={styles.steps}>
          <StepItem number={1} title="住まいを追加する" state="done" />
          {STEPS.map((name, index) => {
            const state = index < position ? 'done' : index === position ? 'current' : 'open';
            // The credential stays in sight until the user leaves, who may not be done yet. Without it, the
            // steps are still there for whoever has to begin again.
            // The first reading may come before the user has compared the device.
            const isShown =
              state === 'current' ||
              (name === 'connection' && token !== null) ||
              (name === 'reading' && step === null);
            const isFolded = state === 'done' && name === 'connection' && token === null;
            return (
              <StepItem
                key={name}
                number={index + 2}
                title={TITLES[name]}
                state={state}
                hasProblem={state === 'current' && problem !== null}
              >
                {isShown && body[name]}
                {isFolded && (
                  <Fold isInner title="手順をもう一度見る">
                    <div className={styles.run}>{body.connection}</div>
                  </Fold>
                )}
              </StepItem>
            );
          })}
        </ol>
      </Section>
      <p className={entry.muted}>
        この画面は閉じても大丈夫です。続きは「設定」からいつでも開けます。
      </p>
    </Page>
  );
}

interface StepProps {
  number: number;
  title: string;
  state: 'done' | 'current' | 'open';
  hasProblem?: boolean;
  children?: ReactNode;
}

const STATES = { done: '完了', current: '進行中', open: '' };

function StepItem({ number, title, state, hasProblem, children }: StepProps) {
  return (
    <li
      className={styles.step}
      data-state={state}
      aria-current={state === 'current' ? 'step' : undefined}
    >
      <span className={styles.mark} aria-hidden="true">
        {state === 'done' ? <CheckIcon /> : number}
      </span>
      <h2>
        {title}
        {state !== 'open' && (
          <span className={styles.state}>{hasProblem ? '確認が必要' : STATES[state]}</span>
        )}
      </h2>
      {children && <div className={styles.body}>{children}</div>}
    </li>
  );
}
