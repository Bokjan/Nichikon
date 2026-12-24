import { Link } from 'react-router';
import type { Site, Summary } from '../../api/client';
import { dateIn, formatMinute, formatPower, isFlowing, withUnit } from '../../format';
import { useAddress } from '../address';
import { shortMomentText } from '../notes';
import type { PeriodData } from '../usePeriod';
import styles from './Details.module.css';
import { Fact, Loading, Partial } from './parts';

type Peak = NonNullable<Summary['pv_power_max']>;

interface Props {
  data: PeriodData;
  site: Site;
}

/** The highest power, and when that was. */
export function Peaks({ data, site }: Props) {
  const { value: summary, hasFailed } = data.summary;
  if (!summary) return <Loading hasFailed={hasFailed} height={8} />;
  const { house_power_max: house, pv_power_max: solar, is_partial } = summary;
  const isCoarse = [house, solar].some(
    (peak) => peak && isFlowing(peak.power_w) && peak.step_s > 60,
  );
  return (
    <>
      <dl className={styles.facts}>
        <One name="消費" peak={house} {...{ data, site }} />
        <One name="発電" peak={solar} {...{ data, site }} />
      </dl>
      <p className={styles.note}>
        毎秒の測定の中で、最も大きかった値です。
        {isCoarse && '古い記録では、時刻はこの範囲までしか分かりません。'}
      </p>
      <Partial isPartial={is_partial} />
    </>
  );
}

function One({ name, peak, data, site }: Props & { name: string; peak: Peak | null }) {
  const addressOf = useAddress(site);
  if (!peak) return <Fact name={name} value={null} about="測定値がありません。" />;
  // Without any generation, the server has the first of many zeros.
  if (!isFlowing(peak.power_w)) {
    return <Fact name={name} value={null} about={`${name}はありませんでした。`} />;
  }
  const { timezone } = site;
  const start = Date.parse(peak.at);
  const end = formatMinute(start + peak.step_s * 1000, timezone);
  const from = shortMomentText(start, timezone, data.period);
  // An hour can end at midnight, which is no time before its start.
  const time = peak.step_s > 60 ? `${from}～${end === '0:00' ? '24:00' : end}` : from;
  const { kind } = data.period;
  return (
    <Fact
      name={name}
      value={withUnit(formatPower(peak.power_w), 'kW')}
      about={
        kind === 'day' ? (
          time
        ) : (
          <Link to={addressOf({ kind: 'day', date: dateIn(start, timezone) })}>{time}</Link>
        )
      }
    />
  );
}
