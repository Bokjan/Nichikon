import { Link } from 'react-router';
import type { Site } from '../../api/client';
import { ChevronRightIcon, ReportIcon } from '../../layout/icons';
import { useWide } from '../../layout/useWide';
import ui from '../../ui/ui.module.css';
import { KINDS, type Limits, type Period } from '../period';
import { NAMES } from '../rows';
import type { PeriodData } from '../usePeriod';
import styles from './ReportLinks.module.css';
import { hasReport, reportAddress } from './reportPeriod';

interface Props {
  site: Site;
  /** What the history shows. */
  data: PeriodData;
  limits: Limits;
}

/** Only of what is over, and only if anything was measured then. */
const isReported = ({ period, summary }: PeriodData, limits: Limits) =>
  hasReport(period, limits) && summary.value?.energy.has_data === true;

/** From a month or a year of the history to its report, beside the other controls. A phone has no room for it there. */
export function ReportButton({ site, data, limits }: Props) {
  if (!useWide() || !isReported(data, limits)) return null;
  return (
    <Link to={reportAddress(site.id, data.period)} className={`${ui.button} ${styles.button}`}>
      <ReportIcon />
      レポート
    </Link>
  );
}

/** The same on a phone, below the totals. */
export function ReportRow({ site, data, limits }: Props) {
  if (useWide() || !isReported(data, limits)) return null;
  return (
    <Link to={reportAddress(site.id, data.period)} className={styles.row}>
      {KINDS[data.period.kind].self}のレポート
      <ChevronRightIcon />
    </Link>
  );
}

interface NewProps {
  site: Site;
  /** `null` if there may be some. Then, there is only the room for them, so that nothing moves when they come. */
  reports: readonly Period[] | null;
}

/** One quiet line on 「現在」 about what is new. */
export function NewReports({ site, reports }: NewProps) {
  if (reports === null) return <p className={styles.line} />;
  if (reports.length === 0) return null;
  return (
    <p className={styles.line}>
      <ReportIcon />
      <span>
        {reports.map((report) => (
          <Link key={report.kind} to={reportAddress(site.id, report)}>
            {NAMES[report.kind === 'year' ? 'year' : 'month'].short(report.from)}
            のレポートができました
          </Link>
        ))}
      </span>
    </p>
  );
}
