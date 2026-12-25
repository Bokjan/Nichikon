import { memo } from 'react';
import type { Power, Site } from '../api/client';
import { Amounts } from '../energy/Amounts';
import { selfSufficiency } from '../energy/shares';
import { formatMinute, withUnit } from '../format';
import { notesOn } from './day';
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
  return (
    <Amounts
      id="totals"
      title="今日の合計"
      time={asOf === null ? null : withUnit(formatMinute(asOf, site.timezone), '時点')}
      shares={[{ name: '自給率', value: energy && selfSufficiency(energy) }]}
      amounts={[
        { place: 'solar', name: '発電', value: energy?.pv_wh ?? null },
        { place: 'house', name: '消費', value: energy?.house_wh ?? null },
        { place: 'grid', name: '買電', value: energy?.bought_wh ?? null },
        { place: 'sold', name: '売電', value: energy?.sold_wh ?? null },
      ]}
      isStale={isStale || asOf !== null}
      notes={energy ? notesOn(energy, power, site.timezone) : []}
      failure={hasFailed ? '今日の合計を取得できません。自動でもう一度試します。' : null}
    />
  );
});
