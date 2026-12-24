import { useQueryClient } from '@tanstack/react-query';
import { type ReactNode, useEffect } from 'react';
import { useParams } from 'react-router';
import type { Site, SiteSettings } from '../api/client';
import { ApiError, isNotFound } from '../api/errors';
import { messageFor } from '../api/messages';
import { useSites } from '../layout/Layout';
import { findSite, rememberSite } from '../layout/sites';
import { Message, Waiting } from '../pages/Message';
import { SiteNotFoundPage } from '../pages/NotFoundPage';
import styles from './Settings.module.css';
import { useSettings } from './useSettings';

interface Props {
  /** How often to look for what has changed. */
  intervalMs: number;
  /** Also gets when the settings have arrived. */
  children: (settings: SiteSettings, updatedAt: number) => ReactNode;
}

/** From a detail to all of the settings. */
export const backTo = ({ id, name }: Site) => ({
  to: `/sites/${id}/settings`,
  label: `${name}の設定`,
});

/** Loads the settings of the home in the address, and keeps them up to date. */
export function SettingsFrame({ intervalMs, children }: Props) {
  const { id = '' } = useParams();
  // As the server writes it, so that no home has a second address.
  const isNumber = /^[1-9]\d{0,14}$/.test(id);
  return isNumber ? (
    // With a key, nothing of one home can be left on the screen of the next.
    <Loaded key={id} id={Number(id)} intervalMs={intervalMs}>
      {children}
    </Loaded>
  ) : (
    <SiteNotFoundPage />
  );
}

function Loaded({ id, intervalMs, children }: Props & { id: number }) {
  const { data, error, refetch, dataUpdatedAt } = useSettings(id, intervalMs);
  const queries = useQueryClient();
  const listed = findSite(useSites(), String(id))?.name;
  const site = data?.site;
  useEffect(() => {
    if (site) rememberSite(site);
  }, [site]);
  const name = site?.name;
  // The list is not asked for as often. Only when the name here changes: after that, the list is newer.
  // biome-ignore lint/correctness/useExhaustiveDependencies: see above
  useEffect(() => {
    if (name && listed && name !== listed) void queries.invalidateQueries({ queryKey: ['sites'] });
  }, [name]);
  if (isNotFound(error)) return <SiteNotFoundPage />;
  if (error instanceof ApiError && error.code === 'not_owner') {
    return (
      <Message
        title="この画面を使えるのは所有者だけです"
        text="設定の変更は、所有者に頼んでください。"
        action={{ label: '「現在」を開く', run: `/sites/${id}` }}
      />
    );
  }
  if (data) {
    return (
      <>
        <div role="status">
          {error && (
            <p className={styles.stale}>
              最新の状態を確認できません。{messageFor(error)}つながると自動で更新します。
            </p>
          )}
        </div>
        {children(data, dataUpdatedAt)}
      </>
    );
  }
  if (!error) return <Waiting />;
  return (
    <Message
      title="設定を表示できません"
      text={`${messageFor(error)}つながると自動で表示します。`}
      action={{ label: 'もう一度試す', run: () => void refetch() }}
    />
  );
}
