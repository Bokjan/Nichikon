import { useMemo } from 'react';
import ui from '../ui/ui.module.css';
import { Curves } from './Curves';
import { Month, SelfSufficiency, System } from './cards';
import styles from './Dashboard.module.css';
import { FlowCard } from './FlowCard';
import { useHighest } from './highest';
import { LastDays } from './LastDays';
import type { MoreProps } from './More';
import type { Large } from './pictures';
import { useFirstDay, useRecent } from './recent';
import { Totals } from './Totals';
import { useYesterday } from './yesterday';

/** Everything about the present at once, for a large screen that is looked at from some distance. */
export default function Dashboard({
  site,
  live,
  today,
  date,
  minute,
  isStale,
  canFetch,
}: MoreProps) {
  const reading = live.reading?.value ?? null;
  const estimate = live.state?.estimate ?? null;
  const firstDay = useFirstDay(site, date, canFetch);
  const recent = useRecent(site, date, firstDay, today.energy, canFetch);
  const yesterday = useYesterday(site, date, firstDay, canFetch);
  const highest = useHighest(today.power.value, isStale ? null : reading);
  const large = useMemo((): Large => ({ highest, estimate }), [highest, estimate]);
  return (
    <div className={styles.board}>
      <FlowCard
        reading={reading}
        isStale={isStale}
        isIslanded={live.state?.grid === 'islanded'}
        minute={minute}
        timeZone={site.timezone}
        large={large}
      />
      <div className={styles.column}>
        <div className={ui.card}>
          <Totals
            energy={today.energy}
            power={today.power.value}
            {...{ site, isStale, yesterday }}
          />
        </div>
        <div className={`${ui.card} ${styles.curves}`}>
          <Curves power={today.power} site={site} now={minute} isFilling />
        </div>
      </div>
      <div className={styles.column}>
        <SelfSufficiency energy={today.energy} today={date} {...{ recent, site, isStale }} />
        <LastDays {...{ recent, site, isStale }} />
        <Month today={date} {...{ recent, site, isStale }} />
        <System live={live} isStale={isStale} />
      </div>
    </div>
  );
}
