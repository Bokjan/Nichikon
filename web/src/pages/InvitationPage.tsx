import { type ReactNode, useEffect, useRef, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { createApi, type InvitationDetails, take } from '../api/client';
import { ApiError, isTemporary } from '../api/errors';
import { messageFor } from '../api/messages';
import { browserZone, formatMoment, person, withUnit } from '../format';
import { APP_NAME } from '../name';
import { useSessionState, useStore } from '../session/context';
import type { Session } from '../session/session';
import styles from '../ui/Form.module.css';
import { Message, Waiting } from '../ui/Message';
import ui from '../ui/ui.module.css';
import { useAction } from '../ui/useAction';
import { Card } from './Card';
import { LoginForm } from './LoginForm';
import { PasswordForm } from './PasswordForm';
import { SessionNotice } from './SessionNotice';
import { useLinkToken } from './useLinkToken';

/**
 * Accepts an invitation, to see a home or to have an account.
 *
 * Whoever comes here may never have seen this program. When the page is loaded again, the link has to be
 * opened again, which works for as long as it has not been used.
 */
export function InvitationPage() {
  const token = useLinkToken();
  const state = useSessionState();
  if (state.kind !== 'in' && state.kind !== 'out') return <SessionNotice state={state} />;
  return (
    <InvitationLink
      key={token}
      token={token}
      session={state.kind === 'in' ? state.session : null}
    />
  );
}

type LinkState =
  | { readonly kind: 'asking' | 'invalid' }
  | { readonly kind: 'failed'; readonly error: unknown }
  | { readonly kind: 'valid'; readonly details: InvitationDetails; readonly user: number };

const isInvalid = (error: unknown) => error instanceof ApiError && error.code === 'invalid_link';

function InvitationLink({ token, session }: { token: string; session: Session | null }) {
  const store = useStore();
  const navigate = useNavigate();
  const [attempt, setAttempt] = useState(0);
  const [link, setLink] = useState<LinkState>({ kind: token ? 'asking' : 'invalid' });
  /** There was no answer when it was accepted. It may have worked all the same. */
  const [isDoubtful, setDoubtful] = useState(false);
  // The answer depends on who is logged in.
  const user = session?.id ?? 0;
  /** Why the page has changed instead of doing what `user` wanted. */
  const [refusal, setRefusal] = useState({ text: '', user: 0, needsLogin: false });
  const isOver = refusal.needsLogin && session !== null;
  const reason = refusal.text && refusal.user !== user && !isOver && <Reason text={refusal.text} />;

  // biome-ignore lint/correctness/useExhaustiveDependencies: another attempt or another user asks again
  useEffect(() => {
    if (!token) return;
    const controller = new AbortController();
    const { signal } = controller;
    take(createApi({ signal }).POST('/api/v1/invitations/lookup', { body: { token } })).then(
      (details) => setLink({ kind: 'valid', details, user }),
      (error) => {
        if (signal.aborted) return;
        setLink(isInvalid(error) ? { kind: 'invalid' } : { kind: 'failed', error });
      },
    );
    return () => controller.abort();
  }, [token, attempt, user]);

  const askAgain = () => {
    setLink({ kind: 'asking' });
    setAttempt((attempt) => attempt + 1);
  };

  /** Runs what uses the invitation up. Throws if the reason can be corrected in the form. */
  const accept = async (action: () => Promise<string>) => {
    setRefusal({ text: '', user, needsLogin: false });
    try {
      navigate(await action(), { replace: true });
    } catch (error) {
      if (isInvalid(error)) {
        setLink({ kind: 'invalid' });
        return;
      }
      const code = error instanceof ApiError ? error.code : null;
      // The page shows somebody who is not logged in any more, or a home that has been added elsewhere.
      if (code === 'other_user' || code === 'unauthenticated') {
        // The form that shows errors goes away with the user to whom it belongs.
        const text = `${messageFor(error)}招待リンクは未使用のままです。`;
        setRefusal({ text, user, needsLogin: code === 'unauthenticated' });
        void store.check();
      } else if (code === 'already_member') askAgain();
      if (isTemporary(error)) {
        setDoubtful(true);
        // The new account may even be logged in.
        void store.check();
      }
      throw error;
    }
  };

  const waiting = (
    <main>
      <Waiting />
    </main>
  );
  switch (link.kind) {
    case 'asking':
      return waiting;
    case 'failed':
      return (
        <main>
          <Message
            title="招待を確認できません"
            text={messageFor(link.error)}
            action={{ label: 'もう一度試す', run: askAgain }}
          />
        </main>
      );
    case 'invalid':
      return (
        <main>
          {isDoubtful ? (
            <Message
              title="この招待はすでに使われています"
              text="先ほどの操作で、すでに参加できている可能性があります。最初の画面を開いて確認してください。アカウントを作った場合は、入力したユーザー名とパスワードでログインできます。"
              action={{ label: '最初の画面へ', run: '/' }}
            />
          ) : (
            <Message
              title="この招待リンクは使えません"
              text="すでに使われたか、期限が切れたか、取り消されています。参加済みの場合は、最初の画面から見られます。まだの場合は、受け取ったリンクをもう一度開くか、送ってくれた人に新しいリンクを頼んでください。"
              action={{ label: '最初の画面へ', run: '/' }}
            />
          )}
        </main>
      );
    case 'valid': {
      // Somebody else has just logged in or out, and the answer is on its way.
      if (link.user !== user) return waiting;
      const { details } = link;
      if (session === null) {
        return (
          <Newcomer
            details={details}
            reason={reason}
            signUp={(username, password) =>
              accept(async () => {
                const site = await store.signUp(token, username, password);
                return site === null ? '/account/new-home' : `/sites/${site}`;
              })
            }
          />
        );
      }
      if (details.already_member) {
        return <Member session={session} details={details} reason={reason} />;
      }
      return (
        <Join
          session={session}
          details={details}
          reason={reason}
          join={() =>
            accept(async () => {
              const { username } = session.account;
              const body = { token, username, new_password: null };
              const accepted = await take(session.api.POST('/api/v1/invitations/accept', { body }));
              // It does not have the new home, and would say that there is none.
              session.queries.removeQueries({ queryKey: ['sites'] });
              return `/sites/${accepted.site_id}`;
            })
          }
        />
      );
    }
  }
}

/**
 * Above everything else, since a button for somebody else may be where the last one was. Gets the focus, so
 * that screen readers read it.
 */
function Reason({ text }: { text: string }) {
  const message = useRef<HTMLParagraphElement>(null);
  useEffect(() => message.current?.focus(), []);
  return (
    <p ref={message} tabIndex={-1} className={styles.reason}>
      {text}
    </p>
  );
}

/** Who invites to what. */
function Invitation({ details, children }: { details: InvitationDetails; children?: ReactNode }) {
  const { site_name, invited_by, expires_at } = details;
  return (
    <>
      <p>
        {site_name === null
          ? `${person(invited_by)}から「${APP_NAME}」に招待されています。太陽光発電や蓄電池の様子を、スマートフォンやパソコンで見られるアプリです。`
          : `${person(invited_by)}から「${site_name}」に招待されています。参加すると、太陽光発電や蓄電池の様子を、スマートフォンやパソコンで見られます。`}
      </p>
      {children}
      <p className={styles.hint}>
        この招待は{withUnit(formatMoment(expires_at, browserZone(), Date.now()), 'まで')}使えます。
      </p>
    </>
  );
}

const titleOf = ({ site_name }: InvitationDetails) =>
  site_name === null ? `「${APP_NAME}」への招待` : `「${site_name}」への招待`;

interface NewcomerProps {
  details: InvitationDetails;
  reason: ReactNode;
  signUp: (username: string, password: string) => Promise<void>;
}

/** Nobody is logged in: they create an account, or log in with the one that they have. */
function Newcomer({ details, reason, signUp }: NewcomerProps) {
  const [hasAccount, setHasAccount] = useState(false);
  const isForSite = details.site_name !== null;
  if (hasAccount) {
    return (
      <Card key="login" title="ログインして参加">
        <p>ログインすると、「{details.site_name}」を追加できます。</p>
        <LoginForm />
        <button type="button" className={ui.action} onClick={() => setHasAccount(false)}>
          アカウントを新しく作る
        </button>
      </Card>
    );
  }
  return (
    <Card key="new" title={titleOf(details)}>
      {reason}
      <Invitation details={details} />
      {!isForSite && (
        <div>
          <p>すでにアカウントをお持ちなら、この招待は不要です。</p>
          <Link to="/login" className={styles.leave}>
            アカウントをお持ちの方はログイン
          </Link>
        </div>
      )}
      {/* Before the form, so that nobody creates a second account because they have not seen it. */}
      {isForSite && (
        <button type="button" className={ui.action} onClick={() => setHasAccount(true)}>
          アカウントをお持ちの方はログイン
        </button>
      )}
      <h2 className={styles.subtitle}>アカウントを作る</h2>
      <p>
        ユーザー名とパスワードを決めてください。次回からのログインに使います。
        {isForSite && `ユーザー名は${person(details.invited_by)}にも表示されます。`}
      </p>
      <PasswordForm
        labels={['アカウントを作って参加', '作っています…']}
        doubt="アカウントを作れたか確認できませんでした。もう一度お試しください。"
        save={(password, _, username) => signUp(username, password)}
      />
      <Leave />
    </Card>
  );
}

interface UserProps {
  session: Session;
  details: InvitationDetails;
  reason: ReactNode;
}

/** Adds the home for the user who is logged in. */
function Join({ session, details, reason, join }: UserProps & { join: () => Promise<void> }) {
  const { run, isPending, error } = useAction();
  return (
    <Card key="join" title={titleOf(details)}>
      {reason}
      <Invitation details={details} />
      <p>
        {session.account.username}としてログインしています。追加すると、このユーザー名が
        {person(details.invited_by)}に表示されます。
      </p>
      <div>
        {/* Always there, because screen readers only notice changes inside of it. */}
        <div role="alert" className={styles.error}>
          {error !== null && (
            <p>
              {messageFor(error)}
              {isTemporary(error) && '追加できたか確認できませんでした。もう一度お試しください。'}
            </p>
          )}
        </div>
        <button
          type="button"
          className={`${ui.action} ${ui.primary} ${styles.submit}`}
          disabled={isPending}
          onClick={() => void run(join)}
        >
          {isPending ? '追加しています…' : 'この住まいを追加'}
        </button>
      </div>
      <OtherUser isDisabled={isPending} />
      <Leave />
    </Card>
  );
}

/** The user who is logged in has nothing to gain: often the owner, who has a look at the link. */
function Member({ session, details, reason }: UserProps) {
  const navigate = useNavigate();
  const { username } = session.account;
  return (
    <Card key="member" title={titleOf(details)}>
      {reason}
      <p>
        {username}としてログインしています。
        {details.site_name === null
          ? `このアカウントで、すでに「${APP_NAME}」を使えます。`
          : `このアカウントでは、「${details.site_name}」をすでに見られます。`}
        この招待は未使用なので、ほかの人が使えます。
      </p>
      <button
        type="button"
        className={`${ui.action} ${ui.primary} ${styles.submit}`}
        onClick={() => navigate('/')}
      >
        最初の画面へ
      </button>
      <OtherUser isDisabled={false} />
    </Card>
  );
}

/** In a window without the buttons of a browser, there is no other way. */
function Leave() {
  return (
    <Link to="/" className={styles.leave}>
      参加せずに最初の画面へ
    </Link>
  );
}

/** The link may be opened where somebody else in the family is logged in. */
function OtherUser({ isDisabled }: { isDisabled: boolean }) {
  const store = useStore();
  return (
    <button
      type="button"
      className={ui.action}
      disabled={isDisabled}
      onClick={() => void store.logout()}
    >
      ログアウトして別のアカウントで参加
    </button>
  );
}
