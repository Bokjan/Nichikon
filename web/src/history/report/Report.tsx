import { useMemo } from 'react';
import { Link } from 'react-router';
import type { Site } from '../../api/client';
import { formatDay, withUnit } from '../../format';
import ui from '../../ui/ui.module.css';
import { addressOf, KINDS, type Limits } from '../period';
import { Amounts, Division } from './Amounts';
import { AverageDay } from './AverageDay';
import { Battery } from './Battery';
import { contentOf, sideOfOther } from './content';
import { Happenings } from './Happenings';
import { MonthCalendar } from './MonthCalendar';
import { Months } from './Months';
import { Records } from './Records';
import styles from './Report.module.css';
import { changesUntil } from './reportPeriod';
import { beginningOf, conclusionOf, measuredText } from './statements';
import type { ReportData } from './useReport';

interface Props {
  data: ReportData;
  site: Site;
  limits: Limits;
}

/** The report of a month or a year that is over: to be read, on the screen or on paper. */
export function Report({ data, site, limits }: Props) {
  const content = useMemo(() => contentOf(data, site, limits), [data, site, limits]);
  if (!content) return null;
  const { period, summary, whole } = content;
  const isMonth = period.kind === 'month';
  const beginning = beginningOf(whole, period, limits.first);
  const yearAgo = sideOfOther(data.yearAgo, limits);
  const { energy } = summary;
  const conclusion = conclusionOf({ period, energy, whole, yearAgo, beginning });
  const until = changesUntil(period, limits.today);
  return (
    <div className={styles.report}>
      <section aria-label="まとめ" className={`${ui.card} ${styles.lead}`} data-wide>
        <p className={styles.main}>
          {conclusion.start}
          {conclusion.number !== null && <strong>{conclusion.number}</strong>}
          {conclusion.end}
        </p>
        {conclusion.details.length > 0 && (
          <p className={styles.details}>{conclusion.details.join('')}</p>
        )}
      </section>
      <Amounts {...content} />
      <Division energy={energy} />
      {isMonth ? (
        <>
          <MonthCalendar {...content} />
          <div className={styles.column}>
            <Records {...content} />
            <Happenings {...content} />
          </div>
          <AverageDay {...content} />
        </>
      ) : (
        <>
          <Months {...content} />
          <Records {...content} />
          <Happenings {...content} />
        </>
      )}
      <Battery {...content} />
      {!isMonth && (
        <p className={`${styles.end} ${styles.more}`} data-wide>
          <Link to={addressOf(site.id, { kind: 'year', date: period.from })}>この年の履歴</Link>
          の「詳しく」に、時間帯ごとの電力量があります。
        </p>
      )}
      <p className={styles.end} data-wide>
        {measuredText(summary, KINDS[period.kind].self, beginning)}
        {until !== null &&
          `測定値が遅れて届くことがあるため、${withUnit(formatDay(until), 'までは')}値が変わる場合があります。`}
      </p>
    </div>
  );
}
