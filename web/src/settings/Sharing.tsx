import { useQuery, useQueryClient } from '@tanstack/react-query';
import { type Invitation, type Member, type Site, take } from '../api/client';
import { isNotFound } from '../api/errors';
import { messageFor } from '../api/messages';
import { dateIn, formatFullDay, person, withUnit } from '../format';
import { useVisible } from '../live/useVisible';
import page from '../pages/AccountPage.module.css';
import { useSession } from '../session/context';
import { Confirm } from './Confirm';
import { useDone } from './Done';
import { Invitations } from './Invitations';
import styles from './Settings.module.css';

/** Somebody may accept an invitation while its owner is looking. */
const INTERVAL_MS = 15_000;

/** 「共有」: who else can see a home, and the invitations for it. For its owner. */
export function Sharing({ site, now }: { site: Site; now: number }) {
  const { api, account } = useSession();
  const isVisible = useVisible();
  const queryKey = ['sharing', site.id];
  const params = { path: { id: site.id } };
  // Together, because an invitation that is used leaves one list for the other.
  const { data, dataUpdatedAt, error, refetch } = useQuery({
    queryKey,
    queryFn: async () => {
      const [{ invitations }, { viewers }] = await Promise.all([
        take(api.GET('/api/v1/sites/{id}/invitations', { params })),
        take(api.GET('/api/v1/sites/{id}/members', { params })),
      ]);
      return { invitations, viewers };
    },
    refetchInterval: isVisible ? INTERVAL_MS : false,
  });
  return (
    <section className={styles.section} aria-labelledby="sharing">
      <h2 id="sharing">共有</h2>
      <p>
        家族などを招待すると、この住まいの「現在」と「履歴」を見てもらえます。招待された人は、設定を変えたり、ほかの人を招待したりはできません。
      </p>
      {/* Always there, because screen readers only notice changes inside of it. */}
      <div role="status" className={styles.quiet}>
        {error && (
          <p className={page.error}>
            {data ? '最新の状態を確認できません。' : '共有の状態を表示できません。'}
            {messageFor(error)}
          </p>
        )}
      </div>
      {error && !data && (
        <div>
          <button type="button" className={page.button} onClick={() => void refetch()}>
            もう一度試す
          </button>
        </div>
      )}
      {data && (
        <>
          <Viewers site={site} viewers={data.viewers} invitations={data.invitations} />
          <h3 className={styles.subtitle}>ほかの人を招待</h3>
          <Invitations
            queryKey={queryKey}
            invitations={data.invitations}
            updatedAt={dataUpdatedAt}
            timeZone={site.timezone}
            now={now}
            hint={`招待された人には、住まいの名前とあなたのユーザー名（${account.username}）が表示されます。`}
            message={`「${site.name}」の発電や蓄電池の様子を見られるアプリ「Nichikon」への招待です。リンクは ${withUnit(7, '日以内')}に一度だけ使えます。`}
            issue={(body) => take(api.POST('/api/v1/sites/{id}/invitations', { params, body }))}
            withdraw={(invitation_id) => {
              const path = { id: site.id, invitation_id };
              return take(
                api.DELETE('/api/v1/sites/{id}/invitations/{invitation_id}', { params: { path } }),
              );
            }}
          />
        </>
      )}
    </section>
  );
}

interface ViewersProps {
  site: Site;
  viewers: readonly Member[];
  invitations: readonly Invitation[];
}

function Viewers({ site, viewers, invitations }: ViewersProps) {
  const { api } = useSession();
  const queries = useQueryClient();
  const { done, say } = useDone();
  const finish = (name: string) => {
    say(`${person(name)}との共有を解除しました。`);
    void queries.invalidateQueries({ queryKey: ['sharing', site.id] });
  };
  const remove = async (user_id: number) => {
    const path = { id: site.id, user_id };
    try {
      await take(api.DELETE('/api/v1/sites/{id}/members/{user_id}', { params: { path } }));
    } catch (error) {
      // They have left by themselves meanwhile, which is just as well.
      if (!isNotFound(error)) throw error;
    }
  };
  return (
    <>
      {done}
      <h3 className={styles.subtitle}>共有している相手</h3>
      {viewers.length === 0 ? (
        <p>まだ誰とも共有していません。</p>
      ) : (
        <ul className={styles.credentials}>
          {viewers.map(({ id, username, since }) => (
            <li key={id} className={styles.credential}>
              <h4>{username}</h4>
              <p className={styles.muted}>{formatFullDay(dateIn(since, site.timezone))}から</p>
              <Confirm
                title={`${person(username)}との共有を解除しますか`}
                button="共有を解除…"
                buttonLabel={`${person(username)}との共有を解除`}
                labels={['共有を解除する', '解除しています…']}
                run={() => remove(id)}
                onDone={() => finish(username)}
                onVanish={() => finish(username)}
              >
                <p>
                  {person(username)}は「{site.name}」を見られなくなります。すでに開いている画面も、
                  {withUnit(1, '分以内')}
                  に見られなくなります。もう一度見せるには、招待し直してください。
                </p>
                {invitations.length > 0 && (
                  <p>
                    未使用の招待リンクが残っています。{person(username)}
                    に送ったものがあれば、それも取り消してください。
                  </p>
                )}
              </Confirm>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
