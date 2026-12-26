import { useQuery } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { useLocation, useParams } from 'react-router';
import { take, type User } from '../api/client';
import { ApiError } from '../api/errors';
import { messageFor } from '../api/messages';
import { browserZone, dateIn, formatFullDay, person, withUnit } from '../format';
import { RESET_PAGE } from '../links';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import { APP_NAME } from '../name';
import { useSession } from '../session/context';
import { Confirm } from '../settings/Confirm';
import { useDone } from '../settings/Done';
import { Invitations } from '../settings/Invitations';
import { IssuedLink } from '../settings/IssuedLink';
import styles from '../settings/Settings.module.css';
import { Badge } from '../ui/Badge';
import { Page } from '../ui/Page';
import { Group, LinkRow } from '../ui/Rows';
import { Section } from '../ui/Section';
import ui from '../ui/ui.module.css';
import { Message, Waiting } from './Message';
import { NotFoundPage } from './NotFoundPage';

/** Somebody may accept an invitation while an administrator is looking. */
const INTERVAL_MS = 15_000;
const KEY = ['admin'];

const ACCOUNT = { to: '/account', label: 'アカウント' };
const BACK = { to: '/admin', label: 'サーバーの管理' };

/** 「サーバーの管理」, for administrators only. It says nothing about the homes of others. */
export function AdminPage() {
  const { account } = useSession();
  return account.is_admin ? <Administration /> : <NotFoundPage />;
}

function Administration() {
  const { section } = useParams();
  // From the side of a wide screen, there is nothing to go back to.
  const isDetail = useLocation().state?.from === ACCOUNT.to;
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
        title="管理画面を表示できません"
        text={`${messageFor(error)}つながると自動で表示します。`}
        action={{ label: 'もう一度試す', run: () => void refetch() }}
      />
    );
  }
  const status = (
    <div role="status" className={styles.quiet}>
      {error && <p className={ui.error}>最新の状態を確認できません。{messageFor(error)}</p>}
    </div>
  );
  const { invitations, users } = data;
  switch (section) {
    case undefined:
      return (
        <Page title="サーバーの管理" {...(isDetail && { back: ACCOUNT })}>
          {status}
          <p>
            このサーバーのユーザーを管理します。管理者でも、共有されていない住まいのデータは見られません。
          </p>
          <Group>
            <LinkRow
              to="/admin/invitations"
              label="ユーザーを招待"
              value={invitations.length > 0 && `招待中${withUnit(invitations.length, '件')}`}
            />
            <LinkRow to="/admin/users" label="ユーザー" value={withUnit(users.length, '人')} />
          </Group>
        </Page>
      );
    case 'invitations':
      return (
        <Page title="ユーザーを招待" back={BACK}>
          {status}
          <p>招待された人は、アカウントを作って自分の住まいを追加できます。</p>
          <p className={styles.muted}>
            家族などに発電や蓄電池の様子を見せるだけなら、住まいの「設定」にある「共有」から招待してください。アカウントもそのときに作れます。
          </p>
          <Invitations
            queryKey={KEY}
            invitations={invitations}
            updatedAt={dataUpdatedAt}
            timeZone={browserZone()}
            now={now}
            disclosure={`招待された人には、あなたのユーザー名（${account.username}）が表示されます。`}
            message={`発電や蓄電池の様子を見られるアプリ「${APP_NAME}」への招待です。リンクは${withUnit(7, '日以内')}に一度だけ使えます。`}
            issue={(body) => take(api.POST('/api/v1/admin/invitations', { body }))}
            withdraw={(invitation_id) => {
              const path = { invitation_id };
              return take(
                api.DELETE('/api/v1/admin/invitations/{invitation_id}', { params: { path } }),
              );
            }}
          />
        </Page>
      );
    case 'users':
      return (
        <Page title="ユーザー" back={BACK}>
          {status}
          <Users users={users} />
        </Page>
      );
    default:
      return <NotFoundPage />;
  }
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
    <>
      <p>
        パスワードを忘れた人には、再設定リンクを作って渡してください。本人がリンクを開いて、新しいパスワードを設定します。
      </p>
      {done}
      {reset && (
        <Section key={reset.token}>
          <IssuedLink
            label="再設定リンク"
            path={RESET_PAGE}
            token={reset.token}
            message={`アプリ「${APP_NAME}」のパスワードを再設定するリンクです（ユーザー名：${reset.username}）。${withUnit(24, '時間以内')}に一度だけ使えます。`}
          >
            <p>
              {person(reset.username)}のパスワードを再設定するリンクです。{withUnit(24, '時間以内')}
              に一度だけ使えます。使った人は、そのまま{person(reset.username)}
              としてログインします。使われたかどうかは、この画面では分かりません。
            </p>
          </IssuedLink>
        </Section>
      )}
      <Group>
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
      </Group>
    </>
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
    <li className={styles.entry}>
      <div>
        <h3>
          {username} {is_admin && <Badge>管理者</Badge>}
        </h3>
        <p className={styles.muted}>
          {formatFullDay(dateIn(created_at, browserZone()))}に登録
          {invited_by !== null && `（${person(invited_by)}が招待）`}
        </p>
      </div>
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
          リンクを作っただけでは何も変わりません。リンクから新しいパスワードを設定すると、今のパスワードは使えなくなり、
          {person(username)}のほかの端末はすべてログアウトされます。
        </p>
        <p>
          リンクを使った人は、{person(username)}
          としてすべての操作ができます。本人に頼まれたときだけ作り、本人だけに渡してください。前に作ったリンクは使えなくなります。
        </p>
      </Confirm>
    </li>
  );
}
