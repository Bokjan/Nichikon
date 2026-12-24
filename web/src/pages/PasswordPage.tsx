import { Link, useNavigate } from 'react-router';
import { linksOf } from '../api/messages';
import { browserZone, dateIn, formatFullDay, formatMinute } from '../format';
import { useSites } from '../layout/Layout';
import { useSession, useStore } from '../session/context';
import styles from '../settings/Settings.module.css';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';
import form from './Form.module.css';
import { PasswordForm } from './PasswordForm';

/** How the password of the logged-in user was set, and a way to change it. */
export function PasswordPage() {
  const store = useStore();
  const { account } = useSession();
  const navigate = useNavigate();
  const { password_set_at, password_set_with_link } = account;
  const zone = browserZone();
  return (
    <Page title="パスワードの変更" back={{ to: '/account', label: 'アカウント' }}>
      {password_set_with_link && <SetWithLink />}
      <Section>
        <p className={styles.muted}>
          設定日時：{formatFullDay(dateIn(password_set_at, zone))}{' '}
          {formatMinute(password_set_at, zone)}
        </p>
        <p>
          変更すると、ほかの端末はすべてログアウトされ、未使用の{linksOf(account)}
          も取り消されます。この端末はログインしたままです。
        </p>
        <PasswordForm
          username={account.username}
          needsCurrent
          labels={['変更する', '変更しています…']}
          doubt="変更できたか確認できませんでした。もう一度お試しください。ログイン画面に移った場合は、新しいパスワードでログインしてください。"
          save={async (next, current) => {
            await store.changePassword(current, next);
            // Everything after the login has begun anew by now. The next screen says that it has worked.
            navigate('/account', { replace: true });
          }}
        />
      </Section>
    </Page>
  );
}

/** An administrator could have used a link without the user, so what to do then is said here. */
function SetWithLink() {
  const own = useSites().filter(({ role }) => role === 'owner');
  return (
    <Section title="再設定リンクで設定されたパスワードです">
      <p>
        管理者が作った再設定リンクが使われました。パスワードを忘れていないのにログインできなくなり、再設定リンクを受け取った場合は、ほかの人がこのアカウントに入った可能性があります。管理者に確認してください。
      </p>
      {own.length > 0 && (
        <>
          <p>
            住まいの設定で、共有している相手とコレクターの認証情報に、心当たりのないものがないか確認してください。どちらも、パスワードを変えても残ります。
          </p>
          <ul>
            {own.map(({ id, name }) => (
              <li key={id}>
                <Link to={`/sites/${id}/settings`} className={form.leave}>
                  「{name}」の設定を確認
                </Link>
              </li>
            ))}
          </ul>
        </>
      )}
    </Section>
  );
}
