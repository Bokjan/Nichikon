import { useMemo } from 'react';
import ui from '../ui/ui.module.css';
import type { PresentProps } from './Columns';
import { Curves } from './Curves';
import { Month, SelfSufficiency, System } from './cards';
import styles from './Dashboard.module.css';
import { FlowCard } from './FlowCard';
import { LastDays } from './LastDays';
import type { Large } from './pictures';
import { useFirstDay, useRecent } from './recent';
import { Totals } from './Totals';
import { useYesterday } from './yesterday';

/** Everything about the present at once, for a large screen that is looked at from some distance. */
export function Dashboard(props: PresentProps) {
  const { site, live, today, date, minute, isStale, highest, weather, canFetch } = props;
  const reading = live.reading?.value ?? null;
  const estimate = live.state?.estimate ?? null;
  const firstDay = useFirstDay(site, date, canFetch);
  const recent = useRecent(site, date, firstDay, today.energy, canFetch);
  const yesterday = useYesterday(site, date, firstDay, canFetch);
  const large = useMemo((): Large => ({ estimate }), [estimate]);
  return (
    <div className={styles.board}>
      <FlowCard
        reading={reading}
        isStale={isStale}
        isIslanded={live.state?.grid === 'islanded'}
        minute={minute}
        timeZone={site.timezone}
        highest={highest}
        weather={weather}
        large={large}
      />
      <div className={styles.column}>
        <div className={ui.card} data-coming={today.energy.value === null || undefined}>
          <Totals
            energy={today.energy}
            power={today.power.value}
            {...{ site, isStale, yesterday }}
            isLarge
          />
        </div>
        <div
          className={`${ui.card} ${styles.curves}`}
          data-coming={today.power.value === null || undefined}
        >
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
