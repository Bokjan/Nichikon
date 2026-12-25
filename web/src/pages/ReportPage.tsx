import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import type { Extent, Site } from '../api/client';
import { messageFor } from '../api/messages';
import { useHomeDate } from '../energy/today';
import { formatFullDay, partsOf, withUnit } from '../format';
import { StepButton } from '../history/parts';
import { addressOf, KINDS, type Period, periodOf, titleOf } from '../history/period';
import { contentOf } from '../history/report/content';
import { Report } from '../history/report/Report';
import styles from '../history/report/Report.module.css';
import { beside, hasReport, readReport, reportAddress } from '../history/report/reportPeriod';
import { useReport } from '../history/report/useReport';
import { useExtent } from '../history/usePeriod';
import { useHeld } from '../history/useShown';
import { ChevronLeftIcon, ChevronRightIcon, HistoryIcon, PrintIcon } from '../layout/icons';
import { useSites } from '../layout/Layout';
import { SharedMark } from '../layout/SiteLinks';
import { findSite, rememberSite } from '../layout/sites';
import { useMinute } from '../live/useMinute';
import { useVisible } from '../live/useVisible';
import { Notice } from '../present/Notice';
import { isIos, isStandalone } from '../pwa/install';
import { useSession } from '../session/context';
import ui from '../ui/ui.module.css';
import { Heading, STAY } from './Heading';
import { Message, Waiting } from './Message';
import { SiteNotFoundPage } from './NotFoundPage';

/** The report of the month or the year in the address, for the home in the address. */
export function ReportPage() {
  const { id, period: text } = useParams();
  const site = findSite(useSites(), id);
  const period = useMemo(() => readReport(text), [text]);
  if (!site) return <SiteNotFoundPage />;
  if (!period) {
    return (
      <Message
        title="このレポートは表示できません"
        text="アドレスの年月が正しくありません。"
        action={{ label: '履歴を表示', run: addressOf(site.id, { kind: 'month', date: null }) }}
      />
    );
  }
  // With a key, nothing of one home can be left on the screen of the next.
  return <Limited key={site.id} site={site} period={period} />;
}

interface Props {
  site: Site;
  period: Period;
}

/** Finds out which reports there are. */
function Limited({ site, period }: Props) {
  const { clock } = useSession();
  const isVisible = useVisible();
  const minute = useMinute(clock, isVisible);
  const { date: today, error } = useHomeDate(site, minute, isVisible);
  const extent = useExtent(site, isVisible);
  if (today === null) {
    if (!error) return <Waiting />;
    return <Message title="レポートを表示できません" text={messageFor(error)} />;
  }
  return <Screen {...{ site, period, today, extent }} canFetch={isVisible} />;
}

interface ScreenProps extends Props {
  today: string;
  /** `null` as long as that is not known. */
  extent: Extent | null;
  canFetch: boolean;
}

function Screen({ site, period, today, extent, canFetch }: ScreenProps) {
  const queries = useQueryClient();
  const first = extent?.first_day ?? null;
  const limits = useMemo(() => ({ first, today }), [first, today]);
  const isPossible = extent?.first_day !== null && hasReport(period, limits);
  // The first record decides what there is to compare with. If it cannot be asked for, neither can the rest.
  const { data, failure, isMissing } = useReport(
    site,
    period,
    limits,
    canFetch && isPossible && extent !== null,
  );
  const shown = useHeld(data);
  useEffect(() => {
    if (!isMissing) rememberSite(site);
    // The list still has it, and would lead back here.
    else void queries.invalidateQueries({ queryKey: ['sites'] });
  }, [isMissing, site, queries]);
  if (isMissing) return <SiteNotFoundPage />;
  if (!isPossible) return <NoReport {...{ site, period, today }} first={extent && first} />;
  const isThere = contentOf(shown, site, limits) !== null;
  const hasFailed = [shown.summary, shown.items, shown.days].some((part) => part.hasFailed);
  const hasNothing = shown.summary.value?.energy.has_data === false;
  if (hasNothing) return <NoReport site={site} period={shown.period} first={first} today={today} />;
  const again =
    failure === null
      ? '自動でもう一度試します。'
      : `${messageFor(failure)}つながると自動で表示します。`;
  const isLacking = failure !== null || (hasFailed && !isThere);
  const problem = isLacking ? { title: 'レポートを取得できません', advice: again } : null;
  return (
    <div className={styles.page}>
      <Bar {...{ site, period, limits }} shown={shown.period} />
      <Notice kind="warning" text={problem} />
      {isThere ? (
        <Report data={shown} {...{ site, limits }} />
      ) : (
        failure === null && !hasFailed && <Waiting />
      )}
    </div>
  );
}

interface BarProps extends Props {
  limits: { readonly first: string | null; readonly today: string };
  /** The period of what is on the screen, which is still the one before for a moment. */
  shown: Period;
}

/** What it is, the ways to others, and to paper. */
function Bar({ site, period, limits, shown }: BarProps) {
  const navigate = useNavigate();
  const { self, moves } = KINDS[period.kind];
  const step = (count: 1 | -1) => {
    const other = beside(period, count, limits);
    // The focus stays here, so that one can go on.
    return other && (() => void navigate(reportAddress(site.id, other), { state: STAY }));
  };
  const title = `${titleOf(shown)}のレポート`;
  return (
    <div className={styles.bar}>
      <div className={styles.titles}>
        <Heading title={`${title} ${site.name}`} className={styles.title}>
          {title}
        </Heading>
        <p className={styles.home}>{site.name}</p>
        <SharedMark site={site} />
      </div>
      <div className={styles.ways}>
        <StepButton label={`${moves?.previous}のレポート`} run={step(-1)} isAlone>
          <ChevronLeftIcon />
        </StepButton>
        <StepButton label={`${moves?.next}のレポート`} run={step(1)} isAlone>
          <ChevronRightIcon />
        </StepButton>
        <Link
          to={addressOf(site.id, { kind: shown.kind, date: shown.from })}
          className={ui.button}
          aria-label={`${self}の履歴`}
        >
          <HistoryIcon />
          履歴
        </Link>
        {canPrint() && (
          <button type="button" className={ui.button} onClick={() => window.print()}>
            <PrintIcon />
            印刷・PDF
          </button>
        )}
      </div>
      {/* The buttons keep the focus, and so say nothing about what has changed. */}
      <p role="status" className={ui.hidden}>
        {title}
      </p>
    </div>
  );
}

/** An app on the home screen of an iPhone or iPad has the function, but nothing happens. In Safari it works. */
const canPrint = () => typeof window.print === 'function' && !(isIos() && isStandalone());

interface NoReportProps extends Props {
  today: string;
  /** The first day of the home with data, `null` if there is none. */
  first: string | null;
}

/** Why there is no report, and where there is something. */
function NoReport({ site, period, today, first }: NoReportProps) {
  const { kind, from, to } = period;
  const { self, name } = KINDS[kind];
  const history = (label: string, date: string | null) => ({
    ...{ label, run: addressOf(site.id, { kind, date }) },
  });
  if (first === null) {
    return (
      <Message
        title="まだ記録がありません"
        text={`測定を始めた${name}が終わると、レポートが表示されます。`}
        action={{ label: '「現在」を開く', run: `/sites/${site.id}` }}
      />
    );
  }
  const limits = { first, today };
  if (to <= first) {
    const start = periodOf(kind, first);
    return (
      <Message
        title={`${self}の記録はありません`}
        text={`記録は${formatFullDay(first)}に始まりました。`}
        action={
          hasReport(start, limits)
            ? { label: '最初のレポートを表示', run: reportAddress(site.id, start) }
            : history('最初の記録を表示', first)
        }
      />
    );
  }
  if (today < to) {
    const last = beside(periodOf(kind, today), -1, limits);
    const { year, month } = partsOf(from);
    const isThisYear = kind === 'month' && year === partsOf(today).year;
    const text = isThisYear ? withUnit(month, '月') : titleOf(period);
    return (
      <Message
        title={from > today ? `${self}はまだ始まっていません` : `${self}のレポートはまだありません`}
        text={`${text}が終わると表示されます。`}
        action={
          last
            ? { label: `${titleOf(last)}のレポートを表示`, run: reportAddress(site.id, last) }
            : history('履歴を表示', null)
        }
        {...(last && { secondAction: history('履歴を表示', null) })}
      />
    );
  }
  return (
    <Message
      title={`${self}のレポートはありません`}
      text="測定が途切れていたため、測定値がありません。"
      action={history('履歴を表示', from)}
    />
  );
}
