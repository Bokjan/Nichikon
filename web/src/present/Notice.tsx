import { Link, useLocation } from 'react-router';
import { withUnit } from '../format';
import { InfoIcon, WarningIcon } from '../layout/icons';
import { from } from '../ui/visited';
import styles from './Notice.module.css';

export interface Text {
  readonly title: string;
  /** Not needed if the link leads to where it is said. */
  readonly advice?: string;
  readonly link?: { readonly label: string; readonly to: string };
}

export interface NoticeProps {
  kind: 'info' | 'warning' | 'fault';
  /** `null` if there is nothing to say. */
  text: Text | null;
  /** Of the values that are still shown. */
  lastReading?: string | null;
  /** Follows the title, for the eye only: another band tells it to screen readers. */
  asOf?: string | null;
  /** Something else has already told it to screen readers. */
  isTold?: boolean;
}

/**
 * A band across the screen.
 *
 * It is always in the document, because screen readers only notice changes inside of a status. They
 * read it when it appears, but not the time below, which can change while it is shown.
 */
export function Notice({ kind, text, lastReading, asOf, isTold }: NoticeProps) {
  const { pathname } = useLocation();
  return (
    <div className={text ? `${styles.notice} ${styles[kind]}` : styles.absent}>
      {text && (kind === 'info' ? <InfoIcon /> : <WarningIcon />)}
      <div>
        <div role={isTold ? undefined : 'status'}>
          {text && (
            <>
              <Title text={text} asOf={asOf} />
              {text.advice && <p>{text.advice}</p>}
            </>
          )}
        </div>
        {text?.link && (
          <Link to={text.link.to} relative="path" state={from(pathname)} className={styles.link}>
            {text.link.label}
          </Link>
        )}
        {text && lastReading && <p className={styles.time}>最後の測定：{lastReading}</p>}
      </div>
    </div>
  );
}

/** What it is about, and if that is over, when it was so. */
export function Title({ text, asOf }: { text: Text; asOf: string | null | undefined }) {
  return (
    <p className={styles.title}>
      {text.title}
      {asOf && <span aria-hidden="true">（{withUnit(asOf, '時点')}）</span>}
    </p>
  );
}
