import { type QueryKey, useQueryClient } from '@tanstack/react-query';
import { type ReactNode, useRef, useState } from 'react';
import type { Invitation, IssuedInvitation, NewInvitation } from '../api/client';
import { isNotFound } from '../api/errors';
import { formatMoment, withUnit } from '../format';
import { INVITATION_PAGE } from '../links';
import { useSession } from '../session/context';
import { Group } from '../ui/Rows';
import { Section } from '../ui/Section';
import { Confirm } from './Confirm';
import { useDone } from './Done';
import { IssuedLink } from './IssuedLink';
import { NameForm } from './NameForm';
import styles from './Settings.module.css';
import { useIssued } from './useIssued';

interface Props {
  /** Of the form, unless the screen is about nothing else. */
  title?: string;
  /** Of the query that has the list. */
  queryKey: QueryKey;
  /** Those that can still be used, and when they have arrived. */
  invitations: readonly Invitation[];
  updatedAt: number;
  timeZone: string;
  now: number;
  /** What the one who is invited gets to see of the user. */
  disclosure: ReactNode;
  /** Goes with the link. */
  message: string;
  issue: (invitation: NewInvitation) => Promise<IssuedInvitation>;
  withdraw: (id: number) => Promise<unknown>;
}

const GONE =
  'この招待は、すでに使われたか、取り消されたか、期限が切れています。使われたかどうかは、一覧で確認してください。';

/** Issues invitations, and shows those that have not been used. For homes and for the server. */
export function Invitations({ title, queryKey, invitations, updatedAt, message, ...props }: Props) {
  const { timeZone, now, disclosure, issue, withdraw } = props;
  const { account } = useSession();
  const queries = useQueryClient();
  const { token, isRevoked, keep, forget } = useIssued(queryKey, invitations, updatedAt);
  const { done, say, sayIssued } = useDone(isRevoked);
  // The form begins anew after each, with an empty field.
  const [count, setCount] = useState(0);
  const refresh = () => void queries.invalidateQueries({ queryKey });
  const save = async (note: string) => {
    const issued = await issue({ note: note || null });
    setCount(count + 1);
    await keep(issued);
    sayIssued('招待リンクを作りました。招待する人に送ってください。');
    refresh();
  };
  return (
    <>
      {done}
      {token !== null && (
        <Section key={token}>
          <IssuedLink label="招待リンク" path={INVITATION_PAGE} token={token} message={message}>
            <p>
              このリンクは {withUnit(7, '日以内')}
              に一度だけ使えます。使われる前なら、下の一覧から取り消せます。
            </p>
          </IssuedLink>
        </Section>
      )}
      <p role="status" className={styles.quiet}>
        {isRevoked && '先ほど作ったリンクは、使われたか取り消されました。'}
      </p>
      <Section {...(title !== undefined && { title })}>
        <NameForm
          key={count}
          isOptional
          label="メモ（任意）"
          hint="例：母。誰への招待かを見分けるためのもので、相手には表示されません。"
          labels={['招待リンクを作る', '作っています…']}
          doubt="未使用の招待に新しいものが増えていても、そのリンクは表示できません。取り消してから、作り直してください。"
          save={save}
        >
          <p>{disclosure}</p>
        </NameForm>
      </Section>
      {invitations.length > 0 && (
        <Group title="未使用の招待">
          {invitations.map((invitation) => (
            <InvitationItem
              key={invitation.id}
              invitation={invitation}
              issuer={invitation.issued_by === account.username ? null : invitation.issued_by}
              moment={(time) => formatMoment(time, timeZone, now)}
              withdraw={withdraw}
              onDone={(text) => {
                forget(invitation.id);
                say(text);
                refresh();
              }}
            />
          ))}
        </Group>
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
    <li className={styles.entry}>
      <div>
        <h3>
          {note ?? 'メモなし'} <span className={styles.muted}>番号 {id}</span>
        </h3>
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
      </div>
      <Confirm
        title={`${name}を取り消しますか`}
        button="取り消す…"
        buttonLabel={`${name}を取り消す`}
        labels={['招待を取り消す', '取り消しています…']}
        run={run}
        onDone={() => onDone(isGone.current ? GONE : `${name}を取り消しました。`)}
        onVanish={() => onDone(GONE)}
      >
        <p>送ったリンクは使えなくなります。必要なときは、新しいリンクを作れます。</p>
      </Confirm>
    </li>
  );
}
