import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useParams } from 'react-router';
import type { Site } from '../api/client';
import { dateIn } from '../format';
import { useSites } from '../layout/Layout';
import { SharedMark } from '../layout/SiteLinks';
import { findSite, rememberSite } from '../layout/sites';
import { useIsOlder, useLive } from '../live/useLive';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import styles from '../notices/Notices.module.css';
import { Now } from '../notices/Now';
import { Past } from '../notices/Past';
import { calmText, isShown, overNow, toldNow } from '../notices/state';
import { useEvents } from '../notices/useEvents';
import { recordedText } from '../notices/words';
import { judge, OLD_S } from '../present/condition';
import { noticesOf } from '../present/notices';
import { useSession } from '../session/context';
import { Page } from '../ui/Page';
import { SiteNotFoundPage } from './NotFoundPage';

/** 「お知らせ」 of the home in the address: what goes on, and what has happened. */
export function NoticesPage() {
  const site = findSite(useSites(), useParams().id);
  // With a key, nothing of one home can be left on the screen of the next.
  return site ? <Notices key={site.id} site={site} /> : <SiteNotFoundPage />;
}

function Notices({ site }: { site: Site }) {
  const { clock } = useSession();
  const queries = useQueryClient();
  const isVisible = useVisible();
  const live = useLive(site.id);
  const condition = judge(live, useIsOlder(live.reading, OLD_S, isVisible));
  const minute = useMinute(clock, isVisible);
  const notices = noticesOf(site, live, condition, minute, '「現在」');
  const present = notices.map(({ text }) => text?.title).join();
  const over = overNow(live, condition);
  const told = toldNow(live, condition);
  const lists = useEvents(site, isVisible, present, (event) => isShown(event, over, told));
  const isMissing = live.status === 'not_found' || lists.isMissing;
  useEffect(() => {
    if (!isMissing) rememberSite(site);
    // The list still has it, and would lead back here.
    else void queries.invalidateQueries({ queryKey: ['sites'] });
  }, [isMissing, site, queries]);
  if (isMissing) return <SiteNotFoundPage />;
  const since = lists.recent.value?.recorded_since;
  return (
    <Page title={`${site.name}のお知らせ`} beside={<SharedMark site={site} />}>
      <Now notices={notices} calm={calmText(live, condition)} />
      <Past {...{ site, lists, minute, over }} />
      {since && (
        <p className={styles.note}>{recordedText(since, site, dateIn(minute, site.timezone))}</p>
      )}
    </Page>
  );
}
