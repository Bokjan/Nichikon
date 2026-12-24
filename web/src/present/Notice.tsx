import { Link, useLocation } from 'react-router';
import { withUnit } from '../format';
import { InfoIcon, WarningIcon } from '../layout/icons';
import { from } from '../ui/visited';
import styles from './Notice.module.css';

interface Text {
  readonly title: string;
  /** Not needed if the link leads to where it is said. */
  readonly advice?: string;
  readonly link?: { readonly label: string; readonly to: string };
}

interface Props {
  kind: 'info' | 'warning' | 'fault';
  /** `null` if there is nothing to say. */
  text: Text | null;
  /** Of the values that are still shown. */
  lastReading?: string | null;
  /** Follows the title, for the eye only: another band tells it to screen readers. */
  asOf?: string | null;
}

/**
 * A band across the screen.
 *
 * It is always in the document, because screen readers only notice changes inside of a status. They
 * read it when it appears, but not the time below, which can change while it is shown.
 */
export function Notice({ kind, text, lastReading, asOf }: Props) {
  const { pathname } = useLocation();
  return (
    <div className={text ? `${styles.notice} ${styles[kind]}` : styles.absent}>
      {text && (kind === 'info' ? <InfoIcon /> : <WarningIcon />)}
      <div>
        <div role="status">
          {text && (
            <>
              <p className={styles.title}>
                {text.title}
                {asOf && <span aria-hidden="true">（{withUnit(asOf, '時点')}）</span>}
              </p>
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
