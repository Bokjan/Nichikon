import { Link, useNavigate } from 'react-router';
import { linksOf } from '../api/messages';
import { useSession, useStore } from '../session/context';
import styles from './AccountPage.module.css';
import { Heading } from './Heading';
import { PasswordForm } from './PasswordForm';

/** Changes the password of the logged-in user. */
export function PasswordPage() {
  const store = useStore();
  const { account } = useSession();
  const navigate = useNavigate();
  return (
    <div className={styles.page}>
      <Heading title="パスワードの変更" className={styles.title} />
      <p>
        変更すると、他の端末はすべてログアウトし、使われていない{linksOf(account)}
        も取り消されます。この端末はログインしたままです。
      </p>
      <PasswordForm
        username={account.username}
        needsCurrent
        labels={['変更する', '変更しています…']}
        doubt="変更できたかどうかは分かりません。もう一度お試しください。ログインの画面に移ったときは、新しいパスワードでログインしてください。"
        save={async (next, current) => {
          await store.changePassword(current, next);
          // Everything after the login has begun anew by now. The next screen says that it has worked.
          navigate('/account', { replace: true });
        }}
      />
      <p>
        <Link to="/account" className={styles.back}>
          アカウントに戻る
        </Link>
      </p>
    </div>
  );
}
