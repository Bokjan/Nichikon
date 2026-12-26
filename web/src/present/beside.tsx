import type { LiveState, Reading } from '../api/client';
import { batteryStream, batteryText, estimateText, fillOf } from '../energy/streams';
import { formatPercent, formatPower, NONE, withUnit } from '../format';
import ui from '../ui/ui.module.css';
import { Level, Stored } from './Battery';
import styles from './beside.module.css';
import { Ring } from './Ring';

/** The highest power of today beside what it is of. */
export function MostToday({ of, watts }: { of: string; watts: number | null }) {
  return (
    <p className={styles.beside}>
      <span className={styles.what}>
        今日の<span className={ui.hidden}>{of}の</span>最大
      </span>{' '}
      <span className={styles.most}>{withUnit(formatPower(watts), 'kW')}</span>
    </p>
  );
}

interface Props {
  reading: Reading | null;
  /** The values are not those of the present. */
  isStale: boolean;
}

/** How much is in the battery, around what flows into it or out of it. */
export function ChargeRing({ reading, isStale }: Props) {
  const percent = reading?.soc_percent ?? null;
  return (
    <Ring
      part={percent === null ? null : fillOf(percent)}
      place="battery"
      width={5.5}
      isStale={isStale}
      change={batteryStream(reading?.battery_power_w ?? null).direction}
    />
  );
}

interface FactsProps extends Props {
  estimate: LiveState['estimate'];
  /**
   * As wide as the card and with a bar, for a picture that has no ring: `across` has the bar in the middle and a name,
   * and `below-bar` begins with it.
   */
  shape?: 'across' | 'below-bar';
}

/** What the card of the battery has on other screens. */
export function BatteryFacts({ reading, estimate, isStale, shape }: FactsProps) {
  const percent = reading?.soc_percent ?? null;
  const state = reading && batteryText(reading);
  const until = reading && !isStale && estimateText(estimate, reading);
  return (
    <section aria-labelledby="battery" className={styles.beside} data-shape={shape}>
      <h3 id="battery" className={shape === 'across' ? styles.what : ui.hidden}>
        蓄電池
      </h3>
      <p className={styles.charge}>
        <span className={styles.what}>残量</span>{' '}
        <span className={styles.percent}>
          {formatPercent(percent)}
          {percent !== null && <span className={styles.unit}>%</span>}
        </span>
      </p>
      {shape && <Level reading={reading} isStale={isStale} />}
      <p className={`${styles.what} ${styles.stored}`}>
        <Stored reading={reading} className={undefined} />
      </p>
      {/* One of them is always there, so that nothing moves. Until when it charges says that it does. */}
      <p className={styles.state}>{until || state || NONE}</p>
    </section>
  );
}
