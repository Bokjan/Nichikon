import { Link } from 'react-router';
import type { Extent, Site } from '../api/client';
import { firstMeasured } from '../energy/power';
import { formatFullDay } from '../format';
import ui from '../ui/ui.module.css';
import styles from './Absence.module.css';
import { useAddress } from './address';
import { KINDS } from './period';
import type { PeriodData } from './usePeriod';

/**
 * Whether there is nothing to show of a period. `false` as long as that is not known: then the frame is
 * there, without numbers.
 */
export function isAbsent(data: PeriodData, extent: Extent | null, today: string): boolean {
  const { period, power, summary } = data;
  if (period.from > today || extent?.first_day === null) return true;
  if (extent && extent.first_day >= period.to) return true;
  const isDrawn = power?.value != null && firstMeasured(power.value) !== null;
  return summary.value !== null && !summary.value.energy.has_data && !isDrawn;
}

interface Props {
  data: PeriodData;
  extent: Extent | null;
  today: string;
  site: Site;
}

/** Why there is nothing to show of a period, and where there is something. */
export function Absence({ data: { period, summary }, extent, today, site }: Props) {
  const { self, moves } = KINDS[period.kind];
  const addressOf = useAddress(site);
  // Where there is nothing in all of the time, the first day may not be known yet.
  if (!moves || (extent && extent.first_day === null)) {
    return (
      <Text title="まだ記録がありません">
        測定を始めると、その日からの履歴がここに表示されます。
      </Text>
    );
  }
  if (period.from > today) {
    return (
      <Text title={`${self}はまだ始まっていません`}>
        「{moves.present}」を押すと、{moves.present}の記録を表示します。
      </Text>
    );
  }
  if (extent?.first_day && extent.first_day >= period.to) {
    return (
      <Text title={`${self}の記録はありません`}>
        記録は{formatFullDay(extent.first_day)}に始まりました。
        <Link to={addressOf({ kind: period.kind, date: extent.first_day })}>最初の記録を表示</Link>
      </Text>
    );
  }
  if (today < period.to) {
    return <Text title={`${moves.present}の測定値はまだありません`}>届くと自動で表示します。</Text>;
  }
  return (
    <Text title={`${self}の測定値はありません`}>
      測定が途切れていました。
      {/* Not if another device has been measured since, or none at all. */}
      {summary.value?.energy_counted_later &&
        'その間の電力量は、次に測定できたときの分に含まれています。'}
    </Text>
  );
}

function Text({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className={`${ui.card} ${styles.absence}`}>
      <p className={styles.title}>{title}</p>
      <p>{children}</p>
    </div>
  );
}
