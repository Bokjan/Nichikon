import { useQuery } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { take, type User } from '../api/client';
import { ApiError } from '../api/errors';
import { messageFor } from '../api/messages';
import { browserZone, dateIn, formatFullDay, person, withUnit } from '../format';
import { RESET_PAGE } from '../links';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import { useSession } from '../session/context';
import { Confirm } from '../settings/Confirm';
import { useDone } from '../settings/Done';
import { Invitations } from '../settings/Invitations';
import { IssuedLink } from '../settings/IssuedLink';
import styles from '../settings/Settings.module.css';
import page from './AccountPage.module.css';
import { Heading } from './Heading';
import { Message, Waiting } from './Message';
import { NotFoundPage } from './NotFoundPage';

/** Somebody may accept an invitation while an administrator is looking. */
const INTERVAL_MS = 15_000;
const KEY = ['admin'];

/** 「サーバーの管理」, for administrators only. It says nothing about the homes of others. */
export function AdminPage() {
  const { account } = useSession();
  return account.is_admin ? <Administration /> : <NotFoundPage />;
}

function Administration() {
  const { api, clock, account } = useSession();
  const isVisible = useVisible();
  const now = useMinute(clock, isVisible);
  // Together, because an invitation that is used becomes a user.
  const { data, dataUpdatedAt, error, refetch } = useQuery({
    queryKey: KEY,
    queryFn: async () => {
      const [{ invitations }, { users }] = await Promise.all([
        take(api.GET('/api/v1/admin/invitations')),
        take(api.GET('/api/v1/admin/users')),
      ]);
      return { invitations, users };
    },
    refetchInterval: isVisible ? INTERVAL_MS : false,
  });
  // Not an administrator any more.
  if (error instanceof ApiError && error.code === 'not_admin') return <NotFoundPage />;
  if (!data) {
    if (!error) return <Waiting />;
    return (
      <Message
        title="管理の画面を表示できません"
        text={`${messageFor(error)}つながると自動で表示します。`}
        action={{ label: 'もう一度試す', run: () => void refetch() }}
      />
    );
  }
  return (
    <div className={styles.page}>
      <Heading title="サーバーの管理" className={page.title} />
      <div role="status" className={styles.quiet}>
        {error && <p className={page.error}>最新の状態を確認できません。{messageFor(error)}</p>}
      </div>
      <p>
        このサーバーを使う人を管理します。管理者でも、ほかの人の家は、共有されていなければ見られません。
      </p>
      <section className={styles.section} aria-labelledby="invitations">
        <h2 id="invitations">利用する人を招待</h2>
        <p>
          招待した人は、このサーバーに自分のアカウントを作り、自分の家を追加できます。家族などにあなたの家を見せるだけなら、家の「設定」にある「共有」から招待してください。アカウントも、そのときに作れます。
        </p>
        <Invitations
          queryKey={KEY}
          invitations={data.invitations}
          updatedAt={dataUpdatedAt}
          timeZone={browserZone()}
          now={now}
          hint={`招待した人には、あなたのユーザー名（${account.username}）が表示されます。`}
          message={`蓄電システムの様子を見られる Nichikon への招待です。リンクは ${withUnit(7, '日間')}、一度だけ使えます。`}
          issue={(body) => take(api.POST('/api/v1/admin/invitations', { body }))}
          withdraw={(invitation_id) => {
            const path = { invitation_id };
            return take(
              api.DELETE('/api/v1/admin/invitations/{invitation_id}', { params: { path } }),
            );
          }}
        />
      </section>
      <Users users={data.users} />
    </div>
  );
}

interface Reset {
  readonly username: string;
  readonly token: string;
}

function Users({ users }: { users: readonly User[] }) {
  const { done, say } = useDone();
  // Only here, and gone with the screen.
  const [reset, setReset] = useState<Reset | null>(null);
  return (
    <section className={styles.section} aria-labelledby="users">
      <h2 id="users">ユーザー</h2>
      <p>
        パスワードを忘れた人には、再設定リンクを作って渡します。本人がリンクを開いて、新しいパスワードを決めます。
      </p>
      {done}
      {reset && (
        <IssuedLink
          key={reset.token}
          label="再設定リンク"
          path={RESET_PAGE}
          token={reset.token}
          message={`Nichikon の新しいパスワードを決めるためのリンクです（ユーザー名：${reset.username}）。${withUnit(24, '時間')}、一度だけ使えます。`}
        >
          <p>
            {person(reset.username)}のパスワードを決め直すリンクです。使えるのは一度だけで、期限は{' '}
            {withUnit(24, '時間')}です。使った人は、{person(reset.username)}
            としてログインした状態になります。使われたかどうかは、ここには表示されません。
          </p>
        </IssuedLink>
      )}
      <ul className={styles.credentials}>
        {users.map((user) => (
          <UserItem
            key={user.id}
            user={user}
            onIssued={(token) => {
              setReset({ username: user.username, token });
              say(`${person(user.username)}の再設定リンクを作りました。本人に送ってください。`);
            }}
          />
        ))}
      </ul>
    </section>
  );
}

function UserItem({ user, onIssued }: { user: User; onIssued: (token: string) => void }) {
  const { api } = useSession();
  const { id, username, is_admin, created_at, invited_by } = user;
  // Only until the question has closed.
  const token = useRef('');
  const issue = async () => {
    const path = { id };
    const issued = api.POST('/api/v1/admin/users/{id}/password-reset', { params: { path } });
    token.current = (await take(issued)).token;
  };
  return (
    <li className={styles.credential}>
      <h3>
        {username} {is_admin && <span className={styles.muted}>管理者</span>}
      </h3>
      <p className={styles.muted}>
        {formatFullDay(dateIn(created_at, browserZone()))}に登録
        {invited_by !== null && `（${person(invited_by)}が招待）`}
      </p>
      <Confirm
        title={`${person(username)}の再設定リンクを作りますか`}
        button="パスワードの再設定…"
        buttonLabel={`${person(username)}のパスワードの再設定`}
        labels={['再設定リンクを作る', '作っています…']}
        run={issue}
        onDone={() => {
          onIssued(token.current);
          token.current = '';
        }}
        onVanish={() => {}}
      >
        <p>
          作っただけでは、何も変わりません。リンクを使って新しいパスワードを決めると、今のパスワードは使えなくなり、
          {person(username)}のほかの端末は、すべてログアウトします。
        </p>
        <p>
          リンクを使った人は、{person(username)}
          としてすべての操作ができます。本人から頼まれたときだけ作り、本人だけに渡してください。前に作ったリンクは使えなくなります。
        </p>
      </Confirm>
    </li>
  );
}
