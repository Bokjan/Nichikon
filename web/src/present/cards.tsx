import { memo } from 'react';
import type { EnergyItem, Site } from '../api/client';
import { AMOUNTS } from '../energy/columns';
import { piecesOf, type Part as Share, sufficiencyIn } from '../energy/split';
import type { Part } from '../energy/update';
import { formatEnergy, formatMinute, NONE, partsOf, withUnit } from '../format';
import { notesOnSide, type Side, sufficiencyOf } from '../history/compare';
import { hasEnergy } from '../history/notes';
import type { LiveSnapshot } from '../live/connection';
import { useIsOlder } from '../live/useLive';
import { Notes } from '../ui/Notes';
import ui from '../ui/ui.module.css';
import styles from './cards.module.css';
import { type Fact, Facts } from './Facts';
import { Ring } from './Ring';
import type { RecentData } from './recent';
import { SILENT_S, systemOf } from './system';

/** From when something is, if that is too long ago. */
export const asOfText = (asOf: number, { timezone }: Site) =>
  withUnit(formatMinute(asOf, timezone), '時点');

interface SufficiencyProps {
  /** The totals of today. */
  energy: Part<EnergyItem>;
  recent: RecentData;
  today: string;
  site: Site;
  /** The totals end with the last reading, which was some time ago. */
  isStale: boolean;
}

/** 「自給率」 of today as a ring, and beside it, what it was at other times. */
export const SelfSufficiency = memo(function SelfSufficiency(props: SufficiencyProps) {
  const { energy, recent, today, site, isStale } = props;
  const share = energy.value && sufficiencyIn(energy.value);
  const { number, limit } = piecesOf(share?.share ?? NONE);
  const isOld = isStale || energy.asOf !== null;
  // The other times are over.
  const isMonthOld = isStale || recent.asOf !== null;
  const { yesterday, month } = recent.value ?? {};
  const { lastYear } = recent;
  const notes = [
    ...(yesterday ? notesOnSide(yesterday, '昨日') : []),
    ...(lastYear ? notesOnSide(lastYear, lastYearName(today)) : []),
  ];
  const fact = (name: string, side: Side | null | undefined, isNoted: boolean): Fact => {
    const { number, limit } = piecesOf(sufficiencyOf(side ?? null)?.share ?? NONE);
    return { name: isNoted ? `${name}＊` : name, value: number, unit: `%${limit}` };
  };
  const hasNotes = (side: Side | null | undefined) => !!side && notesOnSide(side, '').length > 0;
  const facts = [
    // Of what was before the first record, there is nothing to say.
    ...(yesterday === null ? [] : [fact('昨日', yesterday, hasNotes(yesterday))]),
    // What is to be known about this is said with its totals.
    { ...fact('今月', month, false), isStale: isMonthOld },
    ...(lastYear === null ? [] : [fact(lastYearName(today), lastYear, hasNotes(lastYear))]),
  ];
  return (
    <section
      aria-labelledby="sufficiency"
      className={`${ui.card} ${styles.filled}`}
      data-coming={recent.value === null || undefined}
    >
      <div className={ui.head}>
        <h2 id="sufficiency" className={ui.title}>
          自給率
        </h2>
        {energy.asOf !== null && <p className={ui.remark}>{asOfText(energy.asOf, site)}</p>}
      </div>
      <div className={styles.sufficiency}>
        <div className={styles.today} data-stale={isOld || undefined}>
          <Ring part={share && ringPart(share)} place="house" width={10} isStale={isOld} />
          <p>
            <span className={styles.when}>今日</span>{' '}
            <span className={styles.share}>
              {number}
              {share !== null && <span className={styles.unit}>%</span>}
              {limit && <span className={styles.limit}>{limit}</span>}
            </span>
          </p>
        </div>
        <Facts facts={facts} />
      </div>
      <Notes notes={notes} sign="＊" summary="実際の値と異なることがあります" counted="理由" />
    </section>
  );
});

/** The round ends of the ring would meet beyond this, and it would look full. */
const MOST_OF_RING = 0.945;
const ringPart = ({ percent }: Share) =>
  percent < 100 ? Math.min(percent / 100, MOST_OF_RING) : 1;

/** 「去年の12月」 */
const lastYearName = (today: string) => `去年の${withUnit(partsOf(today).month, '月')}`;

interface MonthProps {
  recent: RecentData;
  today: string;
  site: Site;
  /** It ends with the last reading, which was some time ago. */
  isStale: boolean;
}

/** The totals of this month, today included. */
export const Month = memo(function Month({ recent, today, site, isStale }: MonthProps) {
  const { value, asOf, hasFailed } = recent;
  const energy = value?.month?.energy;
  const notes = value?.month ? notesOnSide(value.month, '今月', true) : [];
  const facts = AMOUNTS.slice(0, 4).map(({ place, name, of }) => ({
    ...{ place, name, unit: 'kWh', isStale: isStale || asOf !== null },
    value: energy ? formatEnergy(of(energy)) : NONE,
  }));
  return (
    <section aria-labelledby="month" className={ui.card} data-coming={value === null || undefined}>
      <div className={ui.head}>
        <h2 id="month" className={ui.title}>
          今月
          {notes.length > 0 && <span aria-hidden="true">＊</span>}
        </h2>
        <p className={`${ui.remark} ${styles.once}`} aria-hidden="true">
          kWh
        </p>
        <p className={`${ui.remark} ${styles.end}`}>
          {[
            energy && hasEnergy(energy) && daysText(value.monthFrom, today),
            asOf !== null && asOfText(asOf, site),
          ]
            .filter(Boolean)
            .join('・')}
        </p>
      </div>
      <Facts facts={facts} canPair />
      {hasFailed && (
        <p className={`${ui.remark} ${styles.failure}`}>
          今月の合計を取得できません。自動でもう一度試します。
        </p>
      )}
      <Notes notes={notes} sign="＊" summary="実際の量と異なることがあります" counted="理由" />
    </section>
  );
});

/** 「12月1日～26日」 */
function daysText(from: string, to: string): string {
  const [first, last] = [partsOf(from), partsOf(to)];
  const start = `${withUnit(first.month, '月')}${withUnit(first.day, '日')}`;
  return first.day === last.day ? start : `${start}～${withUnit(last.day, '日')}`;
}

interface SystemProps {
  live: LiveSnapshot;
  isStale: boolean;
}

/** Whether everything is as it should be, in a word each. If something is not, a band says more. */
export function System({ live, isStale }: SystemProps) {
  const isSilent = useIsOlder(live.reading, SILENT_S, live.status !== 'paused');
  return (
    <section aria-labelledby="system" className={ui.card}>
      <div className={ui.head}>
        <h2 id="system" className={ui.title}>
          システム
        </h2>
      </div>
      <Facts facts={systemOf(live, isStale, isSilent)} />
    </section>
  );
}
