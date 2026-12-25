import { memo } from 'react';
import type { Power, Site } from '../api/client';
import { Amounts } from '../energy/Amounts';
import { AMOUNTS } from '../energy/columns';
import { selfSufficiency } from '../energy/shares';
import { formatMinute, NONE, sideBySide, withUnit } from '../format';
import type { Difference } from '../history/compare';
import { Notes } from '../ui/Notes';
import { notesOn } from './day';
import type { Today } from './useToday';
import type { Versus } from './yesterday';

interface Props {
  energy: Today['energy'];
  /** Tells since when there are readings today. */
  power: Power | null;
  site: Site;
  /** They end with the last reading, which was some time ago. */
  isStale: boolean;
  /**
   * On a dashboard, there is room for all amounts, with how they differ from those of yesterday. `null` if there is no
   * yesterday. The share is beside them there.
   */
  yesterday?: Versus | null;
}

/** What has been generated, used, bought and sold since midnight. */
export const Totals = memo(function Totals(props: Props) {
  const { energy: part, power, site, isStale, yesterday } = props;
  const { value: energy, asOf, hasFailed } = part;
  const isLarge = yesterday !== undefined;
  const amounts = isLarge ? AMOUNTS : AMOUNTS.slice(0, MAIN);
  const time = asOf === null ? null : withUnit(formatMinute(asOf, site.timezone), '時点');
  const hours = yesterday?.hours ?? null;
  const notes = yesterday?.notes ?? [];
  return (
    <Amounts
      id="totals"
      title="今日の合計"
      time={[time, hours && `昨日比は${hours}`].filter(Boolean).join('・') || null}
      shares={isLarge ? [] : [{ name: '自給率', value: energy && selfSufficiency(energy) }]}
      amounts={amounts.map(({ place, name, of }) => ({
        ...{ place, name, value: energy && of(energy) },
        than: yesterday ? thanYesterday(yesterday.differences?.get(name)) : undefined,
      }))}
      isStale={isStale || asOf !== null}
      notes={energy ? notesOn(energy, power, site.timezone) : []}
      failure={hasFailed ? '今日の合計を取得できません。自動でもう一度試します。' : null}
      isLarge={isLarge}
    >
      <Notes
        notes={notes}
        sign="※"
        summary={`昨日と比べるときの注意（${withUnit(notes.length, '件')}）`}
      />
    </Amounts>
  );
});

/** Generated, used, bought and sold: those that the vendor's app has here as well. */
const MAIN = 4;

/** As long as there is nothing to compare, the line is there without a value, so that nothing moves. */
function thanYesterday({
  difference = NONE,
  words = '',
  isNoted = false,
}: Partial<Difference> = {}) {
  const isKnown = difference !== NONE;
  return {
    text: sideBySide('昨日比', `${difference}${isNoted ? '※' : ''}`),
    words: isKnown ? `昨日との差：${words}` : '昨日との差は表示できません',
  };
}
