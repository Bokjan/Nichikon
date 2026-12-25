import type { Site } from '../api/client';
import type { LiveSnapshot } from '../live/connection';
import { Month, SelfSufficiency, System } from './cards';
import { LastDays } from './LastDays';
import styles from './More.module.css';
import { useFirstDay, useRecent } from './recent';
import type { Today } from './useToday';

export interface MoreProps {
  site: Site;
  live: LiveSnapshot;
  today: Today;
  /** Which day it is at the home. */
  date: string;
  minute: number;
  isStale: boolean;
  /** Somebody is looking, and the server can be reached. */
  canFetch: boolean;
}

/** What a wide screen shows below everything that a phone has as well. */
export default function More({ site, live, today, date, isStale, canFetch }: MoreProps) {
  const firstDay = useFirstDay(site, date, canFetch);
  const recent = useRecent(site, date, firstDay, today.energy, canFetch);
  return (
    <div className={styles.more}>
      <SelfSufficiency energy={today.energy} today={date} {...{ recent, site, isStale }} />
      <LastDays {...{ recent, site, isStale }} />
      <Month today={date} {...{ recent, site, isStale }} />
      <System live={live} isStale={isStale} />
    </div>
  );
}
