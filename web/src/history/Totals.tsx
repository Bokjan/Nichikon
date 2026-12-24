import { memo } from 'react';
import type { Site } from '../api/client';
import { Amounts } from '../energy/Amounts';
import { AMOUNTS } from '../energy/columns';
import { limitsOf } from '../energy/power';
import { selfConsumption, selfSufficiency } from '../energy/shares';
import { hasEnergy, notesOn, shortMomentText } from './notes';
import { KINDS } from './period';
import type { PeriodData } from './usePeriod';

interface Props {
  data: PeriodData;
  /** The first day of the home with data, `null` as long as that is not known. */
  firstDay: string | null;
  site: Site;
}

/** The energy of the period. */
export const Totals = memo(function Totals({ data, firstDay, site }: Props) {
  const { period, power, summary: part } = data;
  const { timezone: timeZone } = site;
  const { value: summary, time, asOf, hasFailed } = part;
  const energy = summary?.energy;
  const notes =
    summary && time !== null
      ? notesOn(summary, { period, power: power?.value ?? null, firstDay, timeZone, asked: time })
      : [];

  const text = (time: number) => shortMomentText(time, timeZone, period);
  /** Up to when they are, if there was more to come. */
  const until = () => {
    if (!energy?.energy_until || time === null || limitsOf(energy).end <= time) return null;
    return `${text(Date.parse(energy.energy_until))} まで`;
  };
  return (
    <Amounts
      id="totals"
      // Also beside charts that show only a part of it.
      title={`${KINDS[period.kind].self}の合計`}
      time={asOf === null ? until() : `${text(asOf)} 時点`}
      badge={summary?.is_partial && hasEnergy(summary.energy) ? '一部欠測' : null}
      shares={[
        { name: '自給率', value: energy ? selfSufficiency(energy) : null },
        { name: '自家消費率', value: energy ? selfConsumption(energy) : null },
      ]}
      amounts={AMOUNTS.map(({ place, name, of }) => ({
        place,
        name,
        value: energy ? of(energy) : null,
      }))}
      isStale={asOf !== null}
      notes={notes}
      failure={hasFailed ? '合計を取得できません。自動でもう一度試します。' : null}
    />
  );
});
