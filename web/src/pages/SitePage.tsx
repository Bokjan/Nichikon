import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useParams } from 'react-router';
import type { Site } from '../api/client';
import { useHomeDate } from '../energy/today';
import { formatMoment, formatTime, sideBySide } from '../format';
import { NewReports } from '../history/report/ReportLinks';
import { useNewReports } from '../history/report/useReport';
import { useFullView } from '../layout/fullView';
import { ChevronDownIcon } from '../layout/icons';
import { useSites } from '../layout/Layout';
import { useCollapsed } from '../layout/menu';
import { Sheet } from '../layout/Sheet';
import { SharedMark, SiteLinks } from '../layout/SiteLinks';
import { findSite, rememberSite } from '../layout/sites';
import { usePaper } from '../layout/usePaper';
import type { LiveSnapshot } from '../live/connection';
import { useIsOlder, useLive } from '../live/useLive';
import { useMinute } from '../live/useMinute';
import { Clock } from '../present/Clock';
import { Columns } from '../present/Columns';
import { judge, noticeText, OLD_S } from '../present/condition';
import { Dashboard } from '../present/Dashboard';
import { FullViewButtons } from '../present/FullViewButtons';
import { useHighest } from '../present/highest';
import { usePresentLayout } from '../present/layout';
import { Notice, type NoticeProps } from '../present/Notice';
import { NoticeStrip } from '../present/NoticeStrip';
import { useToday } from '../present/useToday';
import { useSession } from '../session/context';
import { ErrorBoundary } from './ErrorBoundary';
import { Heading } from './Heading';
import { SiteNotFoundPage } from './NotFoundPage';
import styles from './SitePage.module.css';

/** A few readings may be late or lost. */
const RECENT_S = 10;

/** 「現在」 of the home in the address. */
export function SitePage() {
  const site = findSite(useSites(), useParams().id);
  // With a key, nothing of one home can be left on the screen of the next.
  return site ? <Present key={site.id} site={site} /> : <SiteNotFoundPage />;
}

function Present({ site }: { site: Site }) {
  const queries = useQueryClient();
  const live = useLive(site.id);
  const isMissing = live.status === 'not_found';
  useEffect(() => {
    if (!isMissing) rememberSite(site);
    // The list still has it, and would lead back here.
    else void queries.invalidateQueries({ queryKey: ['sites'] });
  }, [isMissing, site, queries]);

  if (isMissing) return <SiteNotFoundPage />;
  return <Screen site={site} live={live} />;
}

const FAULT = {
  title: '機器に異常があります',
  advice:
    '蓄電システムのリモコンで内容を確認してください。異常が続く場合は、販売店に相談してください。',
};
/** Whether it is still there cannot be known without new values. */
const PAST_FAULT = { ...FAULT, title: '機器に異常がありました' };

/** The device does not say why, so nothing here may say that there is a power cut. */
const ISLANDED = {
  title: '自立運転中です',
  advice:
    '蓄電システムが、電力会社からの電気を使わずに動いています。停電などのときに、この運転になります。',
};
/** Whether it still does cannot be known, and this has to say so. */
const PAST_ISLANDED = {
  title: '自立運転中でした',
  advice: '蓄電システムが、電力会社からの電気を使わずに動いていました。今の状態は分かりません。',
};

function Screen({ site, live }: { site: Site; live: LiveSnapshot }) {
  const { clock } = useSession();
  const isWatched = live.status !== 'paused';
  const { notice, isStale } = judge(live, useIsOlder(live.reading, OLD_S, isWatched));
  const minute = useMinute(clock, isWatched);
  // Without the server, there is nothing to ask. When it is back, this asks at once. A home in which
  // nothing has been installed yet has no data, and only the state tells whether it is one.
  const hasData = live.state !== null && notice !== 'no_collector';
  const canFetch = isWatched && !live.isLost && hasData;
  const today = useToday(site, canFetch, minute);
  const reading = live.reading?.value ?? null;
  // Here, so that it stays when the layout changes.
  const highest = useHighest(today.power.value, isStale ? null : reading);
  const { isFull } = useFullView();
  const isIslanded = live.state?.grid === 'islanded';
  const hasBand = notice !== null || reading?.fault === true || isIslanded;
  const isCollapsed = useCollapsed();
  const menu = isFull ? 'none' : isCollapsed ? 'collapsed' : 'open';
  const layout = usePresentLayout({ menu, hasBand });
  const isPaper = usePaper();
  const { date } = useHomeDate(site, minute, canFetch);
  const reports = <NewReports site={site} reports={useNewReports(site, date, canFetch)} />;
  const lastReading = reading && formatMoment(reading.ts, site.timezone, minute);
  // When the collector has just come back, new values are only a moment away.
  const isPast = isStale && (notice !== null || live.state?.collector.connection === 'connecting');
  const isReason = notice === 'no_collector' || notice === 'no_reading';
  const shown = { site, live, today, minute, isStale, highest, canFetch };
  const notices: NoticeProps[] = [
    {
      kind: isReason ? 'info' : 'warning',
      text: notice && noticeText(notice, site.role),
      lastReading,
    },
    {
      kind: 'fault',
      text: reading?.fault ? (isPast ? PAST_FAULT : FAULT) : null,
      asOf: isPast ? lastReading : null,
    },
    // Unlike a fault, this comes with the state, which says nothing new until the server is there again. So it is past
    // as soon as the values are old, whatever the reason.
    {
      kind: 'warning',
      text: isIslanded ? (isStale ? PAST_ISLANDED : ISLANDED) : null,
      asOf: isStale ? lastReading : null,
    },
  ];
  // Before there are any values, the notice is what the screen is about. Paper has no bar at the bottom.
  const isStrip = layout === 'narrow' && !isPaper && !isReason;
  const columns = <Columns {...shown} date={date} hasStrip={isStrip && hasBand} />;
  return (
    <>
      <div className={styles.head}>
        <Heading title={site.name} className={styles.title}>
          {/* On a dashboard, the end of a long one is cut off. */}
          <span title={site.name}>{site.name}</span>
        </Heading>
        <SharedMark site={site} />
        {isFull && <OtherSites />}
        <Status
          site={site}
          live={live}
          lastReading={isStale ? lastReading : null}
          isHidden={notice !== null && !isStrip}
        />
        {layout === 'dashboard' && reports}
        {layout === 'dashboard' && <Clock site={site} minute={minute} />}
        {layout !== 'narrow' && <FullViewButtons />}
      </div>
      {layout !== 'dashboard' && reports}
      {!isStrip &&
        // biome-ignore lint/suspicious/noArrayIndexKey: each kind of notice always has the same place
        notices.map((notice, index) => <Notice key={index} {...notice} />)}
      {notice === 'no_collector' ? null : layout === 'dashboard' && date !== null ? (
        // If something only a dashboard has fails, there is still what a phone has.
        <ErrorBoundary fallback={columns}>
          <Dashboard {...shown} date={date} />
        </ErrorBoundary>
      ) : (
        columns
      )}
      {isStrip && <NoticeStrip notices={notices} />}
    </>
  );
}

/** The homes to choose from, as long as there is no menu with them. */
function OtherSites() {
  const sites = useSites();
  if (sites.length < 2) return null;
  return (
    <Sheet
      title="住まいの切り替え"
      buttonLabel="住まいを切り替える"
      button={<ChevronDownIcon />}
      buttonClassName={styles.others}
    >
      {(close) => (
        <nav aria-label="住まい">
          <SiteLinks sites={sites} onSelect={close} />
        </nav>
      )}
    </Sheet>
  );
}

interface StatusProps {
  site: Site;
  live: LiveSnapshot;
  /** When old values are from, with the date if necessary. */
  lastReading: string | null;
  /** A notice says more. */
  isHidden: boolean;
}

/** Whether the values are those of this moment, and from when they are. */
function Status({ site, live, lastReading, isHidden }: StatusProps) {
  const { reading, state, status } = live;
  const isRecent = !useIsOlder(reading, RECENT_S, status !== 'paused') && reading !== null;
  // New values come every second, unless something between here and the device is broken.
  const { connection, device } = state?.collector ?? {};
  if (isHidden) return null;
  return (
    <p className={styles.status}>
      {connection === 'online' && device === 'found' && isRecent && (
        <span className={styles.live}>リアルタイム</span>
      )}
      {status === 'connecting' && <span className={styles.connecting}>接続しています…</span>}
      {/* Without the server, nobody knows. */}
      {status === 'connected' && connection === 'connecting' && (
        <span className={styles.connecting}>コレクターの接続待ち</span>
      )}
      {reading && (
        <span>
          {sideBySide('最終更新', lastReading ?? formatTime(reading.value.ts, site.timezone))}
        </span>
      )}
    </p>
  );
}
