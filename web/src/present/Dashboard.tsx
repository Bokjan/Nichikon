import { useMemo } from 'react';
import { isFlowing } from '../format';
import ui from '../ui/ui.module.css';
import { BatteryFacts, ChargeRing, MostToday } from './beside';
import { Curves } from './Curves';
import { Month, SelfSufficiency, System } from './cards';
import styles from './Dashboard.module.css';
import { Flow, type Large } from './Flow';
import { useHighest } from './highest';
import { LastDays } from './LastDays';
import type { MoreProps } from './More';
import { useFirstDay, useRecent } from './recent';
import { Totals } from './Totals';
import { useYesterday } from './yesterday';

/** Of the sun, from which on it shines as brightly as it can. Few homes have more. */
const BRIGHTEST_W = 6000;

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
  const watts = reading?.pv_power_w ?? null;
  const large = useMemo(
    (): Large => ({
      title: (
        <h2 id="flow" className={ui.title}>
          電力の流れ
        </h2>
      ),
      // By the root, as the eye sees light: a little of it can already be seen.
      glow: isFlowing(watts) ? Math.min(Math.sqrt((watts ?? 0) / BRIGHTEST_W), 1) : 0,
      ring: <ChargeRing reading={reading} isStale={isStale} />,
      beside: {
        solar: <MostToday of="発電" watts={highest.solar} />,
        house: <MostToday of="消費" watts={highest.house} />,
        battery: <BatteryFacts reading={reading} estimate={estimate} isStale={isStale} />,
      },
    }),
    [watts, reading, isStale, estimate, highest],
  );
  return (
    <div className={styles.board}>
      <section aria-labelledby="flow" className={`${ui.card} ${styles.flow}`}>
        <Flow reading={reading} isStale={isStale} large={large} />
      </section>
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
