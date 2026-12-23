import { memo } from 'react';
import type { Power, Site } from '../api/client';
import { formatEnergy, formatMinute, formatPercent } from '../format';
import { notesOn, selfSufficiency } from './day';
import styles from './Totals.module.css';
import type { Today } from './useToday';

interface Props {
  energy: Today['energy'];
  /** Tells since when there are readings today. */
  power: Power | null;
  site: Site;
  /** They end with the last reading, which was some time ago. */
  isStale: boolean;
}

/** What has been generated, used, bought and sold since midnight. */
export const Totals = memo(function Totals({ energy: part, power, site, isStale }: Props) {
  const { value: energy, asOf, hasFailed } = part;
  const share = energy ? selfSufficiency(energy) : null;
  const notes = energy ? notesOn(energy, power, site.timezone) : [];
  const rows = [
    { place: 'solar', name: '発電', value: energy?.pv_wh },
    { place: 'house', name: '消費', value: energy?.house_wh },
    { place: 'grid', name: '買電', value: energy?.bought_wh },
    { place: 'grid', name: '売電', value: energy?.sold_wh },
  ];
  return (
    <section
      aria-labelledby="totals"
      className={styles.totals}
      data-stale={isStale || asOf !== null || undefined}
    >
      <div className={styles.head}>
        <h2 id="totals" className={styles.title}>
          今日の合計
          {notes.length > 0 && <span aria-hidden="true">＊</span>}
        </h2>
        {asOf !== null && <p className={styles.asOf}>{formatMinute(asOf, site.timezone)} 時点</p>}
        <p className={styles.share}>
          自給率{' '}
          <span className={styles.number}>
            {formatPercent(share)}
            {share !== null && ' %'}
          </span>
        </p>
      </div>
      <dl className={styles.tiles}>
        {rows.map(({ place, name, value = null }) => (
          <div key={name} className={styles.tile} data-place={place}>
            <dt>{name}</dt>
            <dd>
              <span className={styles.number}>{formatEnergy(value)}</span>
              {value !== null && <span className={styles.unit}> kWh</span>}
            </dd>
          </div>
        ))}
      </dl>
      {hasFailed && (
        <p className={styles.note}>今日の合計を取得できません。自動でもう一度試します。</p>
      )}
      {notes.map((note) => (
        <p key={note} className={styles.note}>
          <span aria-hidden="true">＊</span>
          {note}
        </p>
      ))}
    </section>
  );
});
