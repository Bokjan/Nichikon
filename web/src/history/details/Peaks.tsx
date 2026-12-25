import { Link } from 'react-router';
import type { Site, Summary } from '../../api/client';
import { dateIn, formatMinute, formatPower, isFlowing, withUnit } from '../../format';
import { useAddress } from '../address';
import { shortMomentText } from '../notes';
import type { PeriodData } from '../usePeriod';
import styles from './Details.module.css';
import { isNothing } from './heat';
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
  const { house_power_max: house, pv_power_max: solar, energy, is_partial } = summary;
  /** The counters go on when nobody reads them, and know of what was not measured. */
  const isNone = (amount: number | null) => amount !== null && isNothing(amount) && !is_partial;
  const isCoarse = [house, solar].some(
    (peak) => peak && isFlowing(peak.power_w) && peak.step_s > 60,
  );
  return (
    <>
      <dl className={styles.facts}>
        <One name="消費" peak={house} isNone={isNone(energy.house_wh)} {...{ data, site }} />
        <One name="発電" peak={solar} isNone={isNone(energy.pv_wh)} {...{ data, site }} />
      </dl>
      <p className={styles.note}>
        毎秒の測定で最も大きかった値です。
        {isCoarse && '古い記録では、時刻がこの範囲までしか分かりません。'}
      </p>
      <Partial isPartial={is_partial} />
    </>
  );
}

/** 「～12:00」 after the time of its start, or nothing if the minute is known. */
export function endOf({ at, step_s }: Peak, timeZone: string): string {
  if (step_s <= 60) return '';
  const end = formatMinute(Date.parse(at) + step_s * 1000, timeZone);
  // An hour can end at midnight, which is no time before its start.
  return `～${end === '0:00' ? '24:00' : end}`;
}

interface OneProps extends Props {
  name: string;
  peak: Peak | null;
  /** Whether there was nothing at all, and not only when it was measured. */
  isNone: boolean;
}

function One({ name, peak, isNone, data, site }: OneProps) {
  const addressOf = useAddress(site);
  if (!peak) return <Fact name={name} value={null} about="測定値がありません。" />;
  // Without any generation, the server has the first of many zeros.
  if (!isFlowing(peak.power_w)) {
    const about = isNone
      ? `${name}はありませんでした。`
      : `測定できた時間内では、${name}はありませんでした。`;
    return <Fact name={name} value={null} about={about} />;
  }
  const { timezone } = site;
  const start = Date.parse(peak.at);
  const time = `${shortMomentText(start, timezone, data.period)}${endOf(peak, timezone)}`;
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
