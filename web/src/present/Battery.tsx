import { memo } from 'react';
import type { LiveState, Reading } from '../api/client';
import { batteryStream, batteryText, estimateText, fillOf, storedEnergy } from '../energy/streams';
import { formatPercent, withUnit } from '../format';
import ui from '../ui/ui.module.css';
import styles from './Battery.module.css';
import { LENGTH, moving, WAVES, WAY } from './Waves';

interface Props {
  /** `null` before the first one. */
  reading: Reading | null;
  estimate: LiveState['estimate'];
  /** Without the estimate and full colours, because the values are not those of the present. */
  isStale: boolean;
}

/** How much is in the battery, what it is doing, and for how long it will. */
export const Battery = memo(function Battery({ reading, estimate, isStale }: Props) {
  const percent = reading?.soc_percent ?? null;
  return (
    <section
      aria-labelledby="battery"
      className={`${ui.card} ${styles.battery}`}
      data-stale={isStale || undefined}
    >
      <div className={ui.head}>
        <h2 id="battery" className={ui.title}>
          蓄電池
        </h2>
        <p className={styles.state}>{reading && batteryText(reading)}</p>
        <p className={styles.estimate}>{reading && !isStale && estimateText(estimate, reading)}</p>
      </div>
      <p className={styles.charge}>
        <span className={styles.what}>残量</span>{' '}
        <span className={styles.percent}>
          {formatPercent(percent)}
          {percent !== null && <span className={styles.unit}>%</span>}
        </span>
        <Stored reading={reading} className={styles.stored} />
      </p>
      <Level reading={reading} isStale={isStale} />
    </section>
  );
});

/** The charge as a bar. While it changes, light flows along it: to the right if it grows, to the left if it shrinks. */
export function Level({ reading, isStale }: Pick<Props, 'reading' | 'isStale'>) {
  const percent = reading?.soc_percent ?? null;
  const { direction } = batteryStream(reading?.battery_power_w ?? null);
  return (
    <div
      className={styles.level}
      data-stale={isStale || undefined}
      data-unknown={percent === null || undefined}
      aria-hidden="true"
    >
      <div className={styles.fill} style={{ transform: `scaleX(${fillOf(percent)})` }} />
      {percent !== null && direction !== 'none' && !isStale && (
        <div
          className={styles.change}
          data-change={direction}
          style={{ width: `${fillOf(percent) * 100}%` }}
        >
          {WAVES.map((wave) => {
            const { className, style } = moving(`translateX(${(WAY / LENGTH) * 100}%)`);
            return (
              <div
                key={wave}
                className={className}
                style={{ ...style, width: `${LENGTH * 100}%` }}
              />
            );
          })}
        </div>
      )}
    </div>
  );
}

interface StoredProps {
  reading: Reading | null;
  className: string | undefined;
}

/** The energy in the battery and what it is a part of. Nothing if that is not known. */
export function Stored({ reading, className }: StoredProps) {
  const stored = reading && storedEnergy(reading);
  if (!stored) return null;
  return (
    <span className={className}>
      <span aria-hidden="true">
        {stored.left} / {withUnit(stored.full, 'kWh')}
      </span>
      <span className={ui.hidden}>
        、{withUnit(stored.full, 'kWhのうち')}
        {withUnit(stored.left, 'kWh')}
      </span>
    </span>
  );
}
