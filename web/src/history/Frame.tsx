import type { ReactNode } from 'react';
import type { Site } from '../api/client';
import { NoCharts } from '../charts/parts';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import ui from '../ui/ui.module.css';
import styles from './Frame.module.css';
import { shortMomentText } from './notes';
import type { Period } from './period';

interface Props {
  period: Period;
  site: Site;
  /** What the values are, beside the heading. */
  remark: string | null;
  /** From when they are, if they are old. */
  asOf: number | null;
  /** What can be done with the charts. */
  bar: ReactNode;
  /** Of the charts, in rem. */
  height: number;
  hasFailed: boolean;
  /** The charts are those of another period, to look at until those of this one are there. */
  isPicture: boolean;
  /** The charts. `null` if there are none. */
  children: ReactNode;
}

/** The section with the charts of a period, or with why they are not there. */
export function Frame(props: Props) {
  const { period, site, remark, asOf, bar, height, hasFailed, isPicture, children } = props;
  return (
    <section aria-labelledby="course">
      <div className={ui.head}>
        <h2 id="course" className={ui.title}>
          推移
        </h2>
        {remark !== null && <p className={ui.remark}>{remark}</p>}
        {asOf !== null && (
          <p className={ui.remark}>{shortMomentText(asOf, site.timezone, period)}&nbsp;時点</p>
        )}
        {bar}
      </div>
      <ErrorBoundary
        address={`${period.kind} ${period.from}`}
        fallback={
          <NoCharts text="グラフを表示できません。画面を再読み込みしてください。" height={height} />
        }
      >
        {children ? (
          // The same element for both, so that the canvases stay.
          <div className={styles.course}>
            {/* A picture is only to look at. Its values are of another time. */}
            <div
              className={isPicture ? styles.picture : undefined}
              aria-hidden={isPicture || undefined}
              inert={isPicture}
            >
              {children}
            </div>
            {isPicture && <p className={styles.loading}>読み込んでいます…</p>}
          </div>
        ) : hasFailed ? (
          <NoCharts text="推移を取得できません。自動でもう一度試します。" height={height} />
        ) : (
          <div className={styles.course}>
            <NoCharts text="" height={height} />
            <p className={styles.loading}>読み込んでいます…</p>
          </div>
        )}
      </ErrorBoundary>
    </section>
  );
}
