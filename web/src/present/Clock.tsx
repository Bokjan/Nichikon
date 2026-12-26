import type { Site } from '../api/client';
import { dateIn, formatDay, formatMinute } from '../format';
import styles from './Clock.module.css';

interface Props {
  site: Site;
  /** The present one by the clock of the server. */
  minute: number;
}

/** What time it is at the home, wherever the screen is. */
export function Clock({ site: { timezone }, minute }: Props) {
  const [hour, ...rest] = formatMinute(minute, timezone).split(':');
  return (
    <p className={styles.clock}>
      <span className={styles.date}>{formatDay(dateIn(minute, timezone))}</span>{' '}
      <span className={styles.time}>
        {hour}
        <span className={styles.colon}>:</span>
        {rest}
      </span>
    </p>
  );
}
