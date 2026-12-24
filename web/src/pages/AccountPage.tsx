import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { Link } from 'react-router';
import { type Site, take } from '../api/client';
import { isNotFound } from '../api/errors';
import { messageFor } from '../api/messages';
import { person, withUnit } from '../format';
import { useSites } from '../layout/Layout';
import { InstallHint } from '../pwa/InstallHint';
import { useHasNewPassword, useSession, useStore } from '../session/context';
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
      <section className={styles.section}>
        <h2>パスワード</h2>
        <p>変更すると、他の端末はすべてログアウトします。</p>
        <Link to="/account/password" className={styles.button}>
          パスワードを変更
        </Link>
      </section>
      <section className={styles.section}>
        <h2>家</h2>
        <p>ご自分の家の蓄電システムを、このサーバーで見られるようにします。</p>
        <Link to="/account/new-home" className={styles.button}>
          家を追加
        </Link>
      </section>
      <SharedHomes />
      <InstallHint />
      <OtherDevices />
      <section className={styles.section}>
        <h2>この端末</h2>
        <button type="button" className={styles.button} onClick={() => void store.logout()}>
          この端末をログアウト
        </button>
      </section>
    </div>
  );
}

/** Says that the password has been changed, once. */
function NewPassword() {
  const hasNewPassword = useHasNewPassword();
  const message = useRef<HTMLParagraphElement>(null);
  // Instead of the heading, so that screen readers read it: they only notice what changes on a screen,
  // and this is there from the beginning.
  useEffect(() => message.current?.focus(), []);
  if (!hasNewPassword) return null;
  return (
    <p ref={message} tabIndex={-1} className={styles.done}>
      パスワードを変更しました。他の端末はログアウトしました。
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
    say(`「${site.name}」から抜けました。`);
    // An answer that is under way may still have it.
    await queries.cancelQueries({ queryKey: ['sites'] });
    queries.setQueryData<Site[]>(['sites'], (sites) => sites?.filter(({ id }) => id !== site.id));
  };
  return (
    <>
      {done}
      {shared.length > 0 && (
        <section className={styles.section}>
          <h2>共有されている家</h2>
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
                  title={`「${site.name}」から抜けますか`}
                  button="この家から抜ける…"
                  buttonLabel={`「${site.name}」から抜ける`}
                  labels={['この家から抜ける', '抜けています…']}
                  run={() => leave(site)}
                  onDone={() => void finish(site)}
                  onVanish={() => void finish(site)}
                >
                  <p>
                    この家を見られなくなります。もう一度見るには、
                    {site.shared_by === null ? '所有者' : person(site.shared_by)}
                    に招待してもらってください。ほかの人には影響しません。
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
      <h2>他の端末</h2>
      <p>
        端末をなくしたときや、ログアウトを忘れたときに使います。この端末はログインしたままで、パスワードも変わりません。
      </p>
      <button
        type="button"
        className={styles.button}
        disabled={logout.isPending}
        onClick={() => logout.mutate()}
      >
        {logout.isPending ? 'ログアウトしています…' : '他の端末をログアウト'}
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
    ? '他にログインしている端末はありませんでした。'
    : `他の端末のログインを ${withUnit(ended, '件')}終了しました。`;
}
