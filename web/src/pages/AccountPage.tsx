import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { Link } from 'react-router';
import { type Site, take } from '../api/client';
import { isNotFound } from '../api/errors';
import { linksOf, messageFor, withdrawnText } from '../api/messages';
import { browserZone, dateIn, formatFullDay, formatMinute, person, withUnit } from '../format';
import { useSites } from '../layout/Layout';
import { InstallHint } from '../pwa/InstallHint';
import { useNewPassword, useSession, useStore } from '../session/context';
import { Confirm } from '../settings/Confirm';
import { useDone } from '../settings/Done';
import styles from './AccountPage.module.css';
import { Heading } from './Heading';

/** 「アカウント」: what concerns the user and not a home. */
export function AccountPage() {
  const store = useStore();
  const { account } = useSession();
  return (
    <div className={styles.page}>
      <Heading title="アカウント" className={styles.title} />
      <NewPassword />
      <section className={styles.section}>
        <h2>ユーザー名</h2>
        <p>{account.username}</p>
      </section>
      <Password />
      <section className={styles.section}>
        <h2>住まい</h2>
        <p>ご自分の蓄電システムを、このアプリで見られるようにします。</p>
        <Link to="/account/new-home" className={styles.button}>
          住まいを追加
        </Link>
      </section>
      <SharedHomes />
      <InstallHint />
      <OtherDevices />
      <section className={styles.section}>
        <h2>この端末</h2>
        <button type="button" className={styles.button} onClick={() => void store.logout()}>
          この端末からログアウト
        </button>
      </section>
    </div>
  );
}

/**
 * How the password was set, and a way to change it. An administrator could have used a link without the user,
 * so what to do then is said here.
 */
function Password() {
  const { account } = useSession();
  const { password_set_at, password_set_with_link } = account;
  const own = useSites().filter(({ role }) => role === 'owner');
  const zone = browserZone();
  return (
    <section className={styles.section}>
      <h2>パスワード</h2>
      <p>
        設定日時：{formatFullDay(dateIn(password_set_at, zone))}{' '}
        {formatMinute(password_set_at, zone)}
        {password_set_with_link && '（管理者が作った再設定リンクを使用）'}
      </p>
      {password_set_with_link && (
        <p>
          パスワードを忘れていないのにログインできなくなり、再設定リンクを受け取った場合は、ほかの人がこのアカウントに入った可能性があります。管理者に確認してください。
        </p>
      )}
      {password_set_with_link && own.length > 0 && (
        <>
          <p>
            住まいの設定で、共有している相手と collector
            の認証情報に、心当たりのないものがないか確認してください。どちらも、パスワードを変えても残ります。
          </p>
          <ul>
            {own.map(({ id, name }) => (
              <li key={id}>
                <Link to={`/sites/${id}/settings`} className={styles.back}>
                  「{name}」の設定を確認
                </Link>
              </li>
            ))}
          </ul>
        </>
      )}
      <p>
        変更すると、ほかの端末はすべてログアウトされ、未使用の{linksOf(account)}
        も取り消されます。
      </p>
      <Link to="/account/password" className={styles.button}>
        パスワードを変更
      </Link>
    </section>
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
        <section className={styles.section}>
          <h2>共有されている住まい</h2>
          <ul className={styles.homes}>
            {shared.map((site) => (
              <li key={site.id}>
                <p>
                  {site.name}
                  {site.shared_by !== null && (
                    <span className={styles.owner}>所有者：{site.shared_by}</span>
                  )}
                </p>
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
          </ul>
        </section>
      )}
    </>
  );
}

function OtherDevices() {
  const { api } = useSession();
  const logout = useMutation({
    mutationFn: () => take(api.DELETE('/api/v1/account/sessions')),
    // As for everything else, see `Session`.
    networkMode: 'always',
  });
  return (
    <section className={styles.section}>
      <h2>ほかの端末</h2>
      <p>
        端末をなくしたときや、ログアウトし忘れたときに使います。この端末はログインしたままで、パスワードも変わりません。
      </p>
      <button
        type="button"
        className={styles.button}
        disabled={logout.isPending}
        onClick={() => logout.mutate()}
      >
        {logout.isPending ? 'ログアウトしています…' : 'ほかの端末からログアウト'}
      </button>
      {/* Both are always there, because screen readers only notice changes inside of them. */}
      <div>
        <p role="status">{logout.data && resultText(logout.data.ended)}</p>
        <p role="alert" className={styles.error}>
          {logout.error && messageFor(logout.error)}
        </p>
      </div>
    </section>
  );
}

/** A browser that has been closed without a logout counts too, so there can be more than devices. */
function resultText(ended: number): string {
  return ended === 0
    ? 'ほかにログイン中の端末はありませんでした。'
    : `ほかの端末からログアウトしました（${withUnit(ended, '件')}）。`;
}
