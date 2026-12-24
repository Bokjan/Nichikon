import { type QueryKey, useQueryClient } from '@tanstack/react-query';
import { type ReactNode, useRef, useState } from 'react';
import type { Invitation, IssuedInvitation, NewInvitation } from '../api/client';
import { isNotFound } from '../api/errors';
import { formatMoment, withUnit } from '../format';
import { INVITATION_PAGE } from '../links';
import { useSession } from '../session/context';
import { Confirm } from './Confirm';
import { useDone } from './Done';
import { IssuedLink } from './IssuedLink';
import { NameForm } from './NameForm';
import styles from './Settings.module.css';
import { useIssued } from './useIssued';

interface Props {
  /** Of the query that has the list. */
  queryKey: QueryKey;
  /** Those that can still be used, and when they have arrived. */
  invitations: readonly Invitation[];
  updatedAt: number;
  timeZone: string;
  now: number;
  /** What the one who is invited gets to see of the user. */
  hint: ReactNode;
  /** Goes with the link. */
  message: string;
  issue: (invitation: NewInvitation) => Promise<IssuedInvitation>;
  withdraw: (id: number) => Promise<unknown>;
}

const GONE =
  'この招待は、もう使われたか、取り消されたか、期限が切れています。使われたかどうかは、一覧で確かめてください。';

/** Issues invitations, and shows those that have not been used. For homes and for the server. */
export function Invitations({ queryKey, invitations, updatedAt, message, ...props }: Props) {
  const { timeZone, now, hint, issue, withdraw } = props;
  const { account } = useSession();
  const queries = useQueryClient();
  const { done, say } = useDone();
  const { token, isRevoked, keep } = useIssued(queryKey, invitations, updatedAt);
  // The form begins anew after each, with an empty field.
  const [count, setCount] = useState(0);
  // Once the link has gone, nobody can be asked to send it any more.
  const [isAboutLink, setAboutLink] = useState(false);
  const finish = (text: string, isAboutLink = false) => {
    say(text);
    setAboutLink(isAboutLink);
    void queries.invalidateQueries({ queryKey });
  };
  const save = async (note: string) => {
    const issued = await issue({ note: note || null });
    setCount(count + 1);
    await keep(issued);
    finish('招待リンクを作りました。招待する人に送ってください。', true);
  };
  return (
    <>
      {!(isRevoked && isAboutLink) && done}
      {token !== null && (
        <IssuedLink
          key={token}
          label="招待リンク"
          path={INVITATION_PAGE}
          token={token}
          message={message}
        >
          <p>
            使えるのは一度だけで、期限は {withUnit(7, '日間')}
            です。使われるまでは、下の一覧から取り消せます。
          </p>
        </IssuedLink>
      )}
      <p role="status" className={styles.quiet}>
        {isRevoked && '作ったリンクは、使われたか、取り消されたため、表示を消しました。'}
      </p>
      <NameForm
        key={count}
        isOptional
        label="招待する人のメモ（なくてもかまいません）"
        hint={<>例：母。未使用の招待を見分けるためのもので、招待した人には表示されません。{hint}</>}
        labels={['招待リンクを作る', '作っています…']}
        doubt="作れていても、そのリンクはもう表示できません。未使用の招待に増えていたら取り消して、作り直してください。"
        save={save}
      />
      {invitations.length > 0 && (
        <>
          <h3 className={styles.subtitle}>未使用の招待</h3>
          <ul className={styles.credentials}>
            {invitations.map((invitation) => (
              <InvitationItem
                key={invitation.id}
                invitation={invitation}
                issuer={invitation.issued_by === account.username ? null : invitation.issued_by}
                moment={(time) => formatMoment(time, timeZone, now)}
                withdraw={withdraw}
                onDone={(text) => finish(text)}
              />
            ))}
          </ul>
        </>
      )}
    </>
  );
}

interface ItemProps {
  invitation: Invitation;
  /** If somebody else has issued it. */
  issuer: string | null;
  moment: (time: string) => string;
  withdraw: (id: number) => Promise<unknown>;
  onDone: (text: string) => void;
}

function InvitationItem({ invitation, issuer, moment, withdraw, onDone }: ItemProps) {
  const { id, note, created_at, expires_at } = invitation;
  // Two of them can have the same note, or none.
  const name = `${note === null ? 'メモのない招待' : `「${note}」への招待`}（番号 ${id}）`;
  const isGone = useRef(false);
  const run = async () => {
    try {
      await withdraw(id);
    } catch (error) {
      // Nothing is left to withdraw. But whoever has used it can see the home now, so it must not look as
      // if it had worked.
      if (!isNotFound(error)) throw error;
      isGone.current = true;
    }
  };
  return (
    <li className={styles.credential}>
      <h4>
        {note ?? 'メモなし'} <span className={styles.muted}>番号 {id}</span>
      </h4>
      <dl className={styles.facts}>
        <dt>作成</dt>
        <dd>{moment(created_at)}</dd>
        <dt>期限</dt>
        <dd>{moment(expires_at)}</dd>
        {issuer !== null && (
          <>
            <dt>作った人</dt>
            <dd>{issuer}</dd>
          </>
        )}
      </dl>
      <Confirm
        title={`${name}を取り消しますか`}
        button="取り消す…"
        buttonLabel={`${name}を取り消す`}
        labels={['招待を取り消す', '取り消しています…']}
        run={run}
        onDone={() => onDone(isGone.current ? GONE : `${name}を取り消しました。`)}
        onVanish={() => onDone(GONE)}
      >
        <p>送ったリンクは使えなくなります。必要になったら、新しいリンクを作れます。</p>
      </Confirm>
    </li>
  );
}
