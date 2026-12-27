import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { type Site, take } from '../api/client';
import { isNotFound } from '../api/errors';
import { messageFor, withdrawnText } from '../api/messages';
import { type Appearance, chooseAppearance, useAppearance } from '../appearance';
import { browserZone, dateIn, formatFullDay, person, withUnit } from '../format';
import { useSites } from '../layout/Layout';
import { useDevice } from '../notifications/useDevice';
import { InstallHint } from '../pwa/InstallHint';
import { isStandalone } from '../pwa/install';
import { useNewPassword, useSession, useStore } from '../session/context';
import { Confirm } from '../settings/Confirm';
import { useDone } from '../settings/Done';
import styles from '../ui/Entry.module.css';
import { ReloadIcon } from '../ui/icons';
import { Notice } from '../ui/Notice';
import { Page } from '../ui/Page';
import { FactRow, Group, LinkRow } from '../ui/Rows';
import { Segments } from '../ui/Segments';
import ui from '../ui/ui.module.css';

/** 「アカウント」: what concerns the user and not a home. */
export function AccountPage() {
  const { account } = useSession();
  const { username, is_admin, password_set_at, password_set_with_link } = account;
  const setOn = formatFullDay(dateIn(password_set_at, browserZone()));
  return (
    <Page title="アカウント">
      <NewPassword />
      {/* An administrator could have used the link without the user. What to do then is where it can be done. */}
      <Notice
        kind="info"
        text={
          password_set_with_link
            ? {
                title: 'パスワードは再設定リンクで設定されています',
                advice: '心当たりがない場合は、ほかの人がこのアカウントに入った可能性があります。',
                link: { label: '確認することを見る', to: 'password' },
              }
            : null
        }
      />
      <Group>
        <FactRow label="ユーザー名" value={username} />
        <LinkRow to="/account/password" label="パスワード" value={`${setOn}に設定`} />
        <NotificationsRow />
      </Group>
      <SharedHomes />
      <Group>
        <LinkRow
          to="/account/new-home"
          label="住まいを追加"
          remark="ご自分の蓄電システムを、このアプリで見られるようにします"
        />
        {is_admin && <LinkRow to="/admin" label="サーバーの管理" />}
      </Group>
      <Look />
      <Logout />
      <Group>
        <ReloadRow />
        <LinkRow to="/licenses" label="ライセンス" />
      </Group>
      {/* Last, since it can come a moment later than the rest. */}
      <InstallHint />
    </Page>
  );
}

/** With how it is on this device, as soon as that is certain. */
function NotificationsRow() {
  const { device, isUncertain } = useDevice(false);
  const isOff = device?.kind === 'off' || device?.kind === 'denied';
  const value = device?.kind === 'on' ? 'オン' : isOff ? 'オフ' : null;
  return (
    <LinkRow
      to="/account/notifications"
      label="通知"
      value={value && !isUncertain && `この端末：${value}`}
    />
  );
}

const APPEARANCES: readonly { value: Appearance; name: string }[] = [
  { value: 'system', name: '自動' },
  { value: 'light', name: 'ライト' },
  { value: 'dark', name: 'ダーク' },
];

/** Light or dark. It belongs to this browser and not to the account: a screen on the wall can stay dark. */
function Look() {
  return (
    <Group title="外観">
      <li className={styles.entry}>
        <div>
          <p className={styles.muted}>
            「自動」では、この端末の設定に合わせます。ほかの端末の表示は変わりません。
          </p>
        </div>
        <Segments
          legend="外観"
          options={APPEARANCES}
          value={useAppearance()}
          onChoose={chooseAppearance}
        />
      </li>
    </Group>
  );
}

/** Only for a window without the buttons of a browser. Everything on the screen renews itself, but who knows. */
function ReloadRow() {
  if (!isStandalone()) return null;
  return (
    <li>
      <button type="button" className={ui.row} onClick={() => window.location.reload()}>
        画面を再読み込み
        <ReloadIcon />
      </button>
    </li>
  );
}

/** Says that the password has been changed, once. */
function NewPassword() {
  const newPassword = useNewPassword();
  const message = useRef<HTMLParagraphElement>(null);
  // Instead of the heading, so that screen readers read it: they only notice what changes on a screen,
  // and this is there from the beginning.
  useEffect(() => message.current?.focus(), []);
  if (newPassword === null) return null;
  return (
    <p ref={message} tabIndex={-1} className={styles.done}>
      パスワードを変更しました。ほかの端末からはログアウトしました。
      {withdrawnText(newPassword)}
    </p>
  );
}

/** The homes of others, and a way out of them. */
function SharedHomes() {
  const { api } = useSession();
  const queries = useQueryClient();
  const { done, say } = useDone();
  const shared = useSites().filter(({ role }) => role === 'viewer');
  const leave = async (site: Site) => {
    const path = { id: site.id };
    try {
      await take(api.DELETE('/api/v1/sites/{id}/membership', { params: { path } }));
    } catch (error) {
      // The owner has just ended the sharing, which comes to the same.
      if (!isNotFound(error)) throw error;
    }
  };
  const finish = async (site: Site) => {
    say(`「${site.name}」の共有から抜けました。`);
    // An answer that is under way may still have it.
    await queries.cancelQueries({ queryKey: ['sites'] });
    queries.setQueryData<Site[]>(['sites'], (sites) => sites?.filter(({ id }) => id !== site.id));
  };
  return (
    <>
      {done}
      {shared.length > 0 && (
        <Group title="共有されている住まい">
          {shared.map((site) => (
            <li key={site.id} className={styles.entry}>
              <div>
                <h3>{site.name}</h3>
                {site.shared_by !== null && (
                  <p className={styles.muted}>所有者：{person(site.shared_by)}</p>
                )}
              </div>
              <Confirm
                title={`「${site.name}」の共有から抜けますか`}
                button="共有から抜ける…"
                buttonLabel={`「${site.name}」の共有から抜ける`}
                labels={['共有から抜ける', '処理しています…']}
                run={() => leave(site)}
                onDone={() => void finish(site)}
                onVanish={() => void finish(site)}
              >
                <p>
                  この住まいのデータを見られなくなります。もう一度見るには、
                  {site.shared_by === null ? '所有者' : person(site.shared_by)}
                  からの招待が必要です。ほかの人には影響しません。
                </p>
              </Confirm>
            </li>
          ))}
        </Group>
      )}
    </>
  );
}

/** Here, and everywhere else. */
function Logout() {
  const store = useStore();
  const { api } = useSession();
  const logout = useMutation({
    mutationFn: () => take(api.DELETE('/api/v1/account/sessions')),
    // As for everything else, see `Session`.
    networkMode: 'always',
  });
  return (
    <Group title="ログアウト">
      <li className={styles.entry}>
        <div>
          <h3>ほかの端末</h3>
          <p className={styles.muted}>
            端末をなくしたときや、ログアウトし忘れたときに使います。この端末はログインしたままで、パスワードも変わりません。
          </p>
        </div>
        <button
          type="button"
          className={`${ui.action} ${styles.equal}`}
          disabled={logout.isPending}
          onClick={() => logout.mutate()}
        >
          {logout.isPending ? 'ログアウトしています…' : 'ほかの端末からログアウト'}
        </button>
        {/* Both are always there, because screen readers only notice changes inside of them. */}
        <div className={styles.result}>
          <p role="status">{logout.data && resultText(logout.data.ended)}</p>
          <p role="alert" className={ui.error}>
            {logout.error && messageFor(logout.error)}
          </p>
        </div>
      </li>
      <li className={styles.entry}>
        <h3>この端末</h3>
        <button
          type="button"
          className={`${ui.action} ${styles.equal}`}
          onClick={() => void store.logout()}
        >
          この端末からログアウト
        </button>
      </li>
    </Group>
  );
}

/** A browser that has been closed without a logout counts too, so there can be more than devices. */
function resultText(ended: number): string {
  return ended === 0
    ? 'ほかにログイン中の端末はありませんでした。'
    : `ほかの端末からログアウトしました（${withUnit(ended, '件')}）。`;
}
