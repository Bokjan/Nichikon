import { useQueryClient } from '@tanstack/react-query';
import { lazy, type ReactNode, Suspense, useCallback, useEffect, useMemo, useState } from 'react';
import { useLocation, useNavigate, useParams } from 'react-router';
import type { Site } from '../api/client';
import { messageFor } from '../api/messages';
import { useHomeDate } from '../energy/today';
import { Absence, isAbsent } from '../history/Absence';
import { BarCourse } from '../history/Bars';
import { Course } from '../history/Charts';
import { Comparison } from '../history/Comparison';
import { type Compare, compareSearch, readCompare } from '../history/compare';
import { NO_DETAILS } from '../history/details/state';
import { PeriodBar } from '../history/PeriodBar';
import { addressOf, type Choice, KINDS, periodOf, readChoice, titleOf } from '../history/period';
import { Rows } from '../history/Table';
import { Totals } from '../history/Totals';
import { useExtent, usePeriod } from '../history/usePeriod';
import { useShown } from '../history/useShown';
import { useSites } from '../layout/Layout';
import { SharedMark } from '../layout/SiteLinks';
import { findSite, rememberSite } from '../layout/sites';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import { Notice } from '../present/Notice';
import { useSession } from '../session/context';
import { ErrorBoundary } from './ErrorBoundary';
import { Heading, STAY } from './Heading';
import styles from './HistoryPage.module.css';
import { Message, Waiting } from './Message';
import { SiteNotFoundPage } from './NotFoundPage';

/** Below everything else, so nobody has to wait for it. */
const Details = lazy(() => import('../history/details/Details'));

/** 「履歴」 of the home in the address, for the period in the address. */
export function HistoryPage() {
  const { id, kind, date } = useParams();
  const site = findSite(useSites(), id);
  const choice = useMemo(() => readChoice(kind, date), [kind, date]);
  if (!site) return <SiteNotFoundPage />;
  if (!choice) {
    return (
      <Message
        title="この期間は表示できません"
        text="アドレスにある日付か、期間の種類が正しくありません。"
        action={{ label: '今日の履歴を表示', run: addressOf(site.id, { kind: 'day', date: null }) }}
      />
    );
  }
  // With a key, nothing of one home can be left on the screen of the next.
  return <History key={site.id} site={site} choice={choice} />;
}

function History({ site, choice }: { site: Site; choice: Choice }) {
  const { clock } = useSession();
  const isVisible = useVisible();
  const minute = useMinute(clock, isVisible);
  const { date: today, error } = useHomeDate(site, minute, isVisible);
  if (today !== null) return <Screen {...{ site, choice, today, minute, isVisible }} />;
  if (!error) return <Waiting />;
  return <Message title="履歴を表示できません" text={messageFor(error)} />;
}

interface ScreenProps {
  site: Site;
  choice: Choice;
  /** The present day at the home. */
  today: string;
  /** The present minute. */
  minute: number;
  isVisible: boolean;
}

/** What a phone shows. A wide screen has room for both. */
type View = 'charts' | 'table';

function Screen({ site, choice, today, minute, isVisible }: ScreenProps) {
  const queries = useQueryClient();
  const [view, setView] = useState<View>('charts');
  const [details, setDetails] = useState(NO_DETAILS);
  const { kind, date } = choice;
  const period = useMemo(() => periodOf(kind, date ?? today), [kind, date, today]);
  const compare = readCompare(useLocation().search);
  const chooseCompare = useChooseCompare(site, choice);
  const extent = useExtent(site, isVisible);
  const firstDay = extent?.first_day ?? null;
  const limits = useMemo(() => ({ first: firstDay, today }), [firstDay, today]);
  const { data, failure, isMissing } = usePeriod(
    site,
    period,
    compare,
    limits,
    isVisible && period.from <= today,
  );
  const { shown, picture } = useShown(data);
  useEffect(() => {
    if (!isMissing) rememberSite(site);
    // The list still has it, and would lead back here.
    else void queries.invalidateQueries({ queryKey: ['sites'] });
  }, [isMissing, site, queries]);
  if (isMissing) return <SiteNotFoundPage />;

  return (
    <>
      <div className={styles.head}>
        <Heading
          title={`${titleOf(shown.period, firstDay)} ${site.name}の履歴`}
          className={styles.title}
        >
          {site.name}の履歴
        </Heading>
        <SharedMark site={site} />
      </div>
      <PeriodBar {...{ site, choice, period, limits }} shown={shown.period} />
      <Notice
        kind="warning"
        text={
          failure === null
            ? null
            : {
                title: '履歴を取得できません',
                advice: `${messageFor(failure)}つながると、自動で表示します。`,
              }
        }
      />
      {isAbsent(shown, extent, today) ? (
        <Absence data={shown} {...{ extent, today, site }} />
      ) : (
        <div className={styles.content} data-view={view}>
          <div className={styles.totals}>
            <Totals data={shown} {...{ firstDay, site }} />
            <Comparison
              data={shown}
              chosen={compare}
              choose={chooseCompare}
              {...{ firstDay, site }}
            />
          </div>
          <fieldset className={styles.views}>
            <legend className={styles.hidden}>グラフと表の切り替え</legend>
            <ViewButton view="charts" current={view} choose={setView}>
              グラフ
            </ViewButton>
            <ViewButton view="table" current={view} choose={setView}>
              表
            </ViewButton>
          </fieldset>
          <div className={styles.charts}>
            {KINDS[shown.period.kind].hasPower ? (
              <Course
                {...{ picture, site, today }}
                data={shown}
                now={minute}
                canFetch={isVisible}
              />
            ) : (
              <BarCourse {...{ picture, site, limits }} data={shown} />
            )}
          </div>
          <div className={styles.table}>
            <Rows data={shown} {...{ site, limits }} />
          </div>
          <ErrorBoundary
            address="details"
            fallback={<p>「詳しく」を表示できません。画面を再読み込みしてください。</p>}
          >
            <Suspense>
              <Details
                data={shown}
                {...{ site, limits }}
                state={details}
                change={setDetails}
                canFetch={isVisible}
              />
            </Suspense>
          </ErrorBoundary>
        </div>
      )}
    </>
  );
}

/** Writes the comparison into the address of the same period. The focus stays on the button. */
function useChooseCompare(site: Site, choice: Choice) {
  const navigate = useNavigate();
  return useCallback(
    (compare: Compare | null) =>
      void navigate(addressOf(site.id, choice) + compareSearch(compare), { state: STAY }),
    [navigate, site.id, choice],
  );
}

interface ViewButtonProps {
  view: View;
  current: View;
  choose: (view: View) => void;
  children: ReactNode;
}

function ViewButton({ view, current, choose, children }: ViewButtonProps) {
  return (
    <button type="button" aria-pressed={view === current} onClick={() => choose(view)}>
      {children}
    </button>
  );
}
