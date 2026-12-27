import { useRef } from 'react';
import type { Site, Weather } from '../api/client';
import { dateIn } from '../format';
import { useNear } from '../layout/near';
import type { LiveSnapshot } from '../live/connection';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import ui from '../ui/ui.module.css';
import { Battery } from './Battery';
import styles from './Columns.module.css';
import { Curves } from './Curves';
import { Month, SelfSufficiency, System } from './cards';
import { FlowCard } from './FlowCard';
import type { Highest } from './highest';
import { LastDays } from './LastDays';
import { useFirstDay, useRecent } from './recent';
import { Totals } from './Totals';
import type { Today } from './useToday';
import { useYesterday } from './yesterday';

export interface PresentProps {
  site: Site;
  live: LiveSnapshot;
  today: Today;
  /** Which day it is at the home. */
  date: string;
  minute: number;
  isStale: boolean;
  /** Of today. */
  highest: Highest;
  /** `null` as long as nothing is known. */
  weather: Weather | null;
  /** Somebody is looking, and the server can be reached. */
  canFetch: boolean;
}

interface Props extends Omit<PresentProps, 'date'> {
  /** `null` as long as only the server knows. */
  date: string | null;
  /** Something is above the bar at the bottom. */
  hasStrip: boolean;
}

/**
 * Everything about the present on a phone, one below the other, and on a tablet or a small PC, in two columns. What
 * matters most comes first, and what is far below is only fetched when somebody comes near it.
 */
export function Columns(props: Props) {
  const { site, live, today, date, minute, isStale, highest, weather, canFetch, hasStrip } = props;
  const reading = live.reading?.value ?? null;
  // Everything has its place before anything is known, and a guess is good enough for that.
  const day = date ?? dateIn(minute, site.timezone);
  const canAsk = canFetch && date !== null;
  const more = useRef<HTMLDivElement>(null);
  const isNear = useNear(more);
  const firstDay = useFirstDay(site, day, canAsk);
  const yesterday = useYesterday(site, day, firstDay, canAsk);
  const recent = useRecent(site, day, firstDay, today.energy, canAsk && isNear);
  return (
    <div className={styles.content} data-strip={hasStrip || undefined}>
      <div className={styles.first}>
        <FlowCard
          reading={reading}
          isStale={isStale}
          isIslanded={live.state?.grid === 'islanded'}
          minute={minute}
          timeZone={site.timezone}
          highest={highest}
          weather={weather}
          className={styles.flow}
        />
        <Battery reading={reading} estimate={live.state?.estimate ?? null} isStale={isStale} />
      </div>
      <div className={ui.card} data-coming={today.energy.value === null || undefined}>
        <Totals energy={today.energy} power={today.power.value} {...{ site, isStale, yesterday }} />
      </div>
      <div
        className={`${ui.card} ${styles.curves}`}
        data-coming={today.power.value === null || undefined}
      >
        <Curves power={today.power} site={site} now={minute} />
      </div>
      <div className={styles.more} ref={more}>
        {/* What is above does not need it. */}
        <ErrorBoundary fallback={null}>
          <SelfSufficiency energy={today.energy} today={day} {...{ recent, site, isStale }} />
          <LastDays {...{ recent, site, isStale }} />
          <Month today={day} {...{ recent, site, isStale }} />
          <System live={live} isStale={isStale} />
        </ErrorBoundary>
      </div>
    </div>
  );
}
