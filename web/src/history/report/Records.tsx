import { Link } from 'react-router';
import type { Summary } from '../../api/client';
import {
  dateIn,
  formatDay,
  formatMinute,
  formatPower,
  isFlowing,
  partsOf,
  sideBySide,
  withUnit,
} from '../../format';
import ui from '../../ui/ui.module.css';
import { endOf } from '../details/Peaks';
import { Partial } from '../details/parts';
import { addressOf } from '../period';
import { NAMES } from '../rows';
import { type Content, choiceOf } from './content';
import facts from './Facts.module.css';
import { Fact, NotesBelow } from './parts';
import {
  extremeShare,
  type Highest,
  highestAmount,
  isKnown,
  isMostlyOwn,
  LEAST,
  leftOutText,
  MOSTLY_PERCENT,
  shareOf,
  tooFewText,
} from './statements';

/** So many days or months that have the same value are named one by one. */
const MOST_ALIKE = 3;

/** What stood out: single days, in a year also its months, and the highest power. */
export function Records({ site, period, summary, rows, days }: Content) {
  const isMonth = period.kind === 'month';
  const title = isMonth ? 'この月のハイライト' : 'この年のハイライト';
  const known = days.filter(isKnown);
  const shared = known.filter((row) => shareOf(row) !== null);
  const months = isMonth ? [] : rows.filter(isKnown);
  const nameOf = (date: string, unit: 'day' | 'month') => {
    const { day, weekdayName } = partsOf(date);
    if (unit === 'day' && isMonth) return `${withUnit(day, '日')}（${weekdayName}）`;
    return unit === 'day' ? formatDay(date) : NAMES.month.short(date);
  };
  const one = (name: string, found: Highest | null, unit: 'day' | 'month', count: number) => (
    <Fact name={name} value={count < LEAST[unit] ? null : (found?.text ?? null)}>
      {count >= LEAST[unit] &&
        found &&
        (found.rows.length > MOST_ALIKE
          ? // Without 「計」, 「5日」 would be the fifth.
            `計${withUnit(found.rows.length, unit === 'day' ? '日' : 'か月')}`
          : found.rows.map(({ date }) => (
              <Link key={date} to={addressOf(site.id, choiceOf(date ?? '', unit))}>
                {nameOf(date ?? '', unit)}
              </Link>
            )))}
    </Fact>
  );
  const peak = (name: string, peak: Summary['pv_power_max']) => {
    if (!peak || !isFlowing(peak.power_w)) return <Fact name={name} value={null} />;
    const date = dateIn(peak.at, site.timezone);
    const time = formatMinute(peak.at, site.timezone) + endOf(peak, site.timezone);
    return (
      <Fact name={name} value={withUnit(formatPower(peak.power_w), 'kW')}>
        <Link to={addressOf(site.id, choiceOf(date, 'day'))}>
          {sideBySide(isMonth ? withUnit(partsOf(date).day, '日') : formatDay(date), time)}
        </Link>
      </Fact>
    );
  };
  const notes = [
    tooFewText(known.length, 'day') ?? leftOutText(days, 'day'),
    isMonth ? null : (tooFewText(months.length, 'month') ?? leftOutText(rows, 'month')),
  ].filter((note) => note !== null);
  return (
    <section aria-labelledby="records" className={ui.card}>
      <div className={ui.head}>
        <h2 id="records" className={ui.title}>
          {title}
        </h2>
      </div>
      <dl className={facts.facts}>
        {!isMonth && (
          <>
            {one(
              '発電が最も多かった月',
              highestAmount(months, (i) => i.pv_wh),
              'month',
              months.length,
            )}
            {one(
              '買電が最も多かった月',
              highestAmount(months, (i) => i.bought_wh),
              'month',
              months.length,
            )}
            {one('自給率が最も高かった月', extremeShare(months, 1), 'month', months.length)}
            {one('自給率が最も低かった月', extremeShare(months, -1), 'month', months.length)}
          </>
        )}
        {one(
          '発電が最も多かった日',
          highestAmount(known, (i) => i.pv_wh),
          'day',
          known.length,
        )}
        {one(
          '消費が最も多かった日',
          highestAmount(known, (i) => i.house_wh),
          'day',
          known.length,
        )}
        <Fact
          name={`自給率${withUnit(MOSTLY_PERCENT, '%以上の日数')}`}
          value={
            shared.length < LEAST.day ? null : withUnit(shared.filter(isMostlyOwn).length, '日')
          }
        >
          {shared.length >= LEAST.day && withUnit(shared.length, '日のうち')}
        </Fact>
        {peak('発電の最大電力', summary.pv_power_max)}
        {peak('消費の最大電力', summary.house_power_max)}
      </dl>
      <NotesBelow notes={notes} sign="" />
      <Partial isPartial={summary.is_partial} />
    </section>
  );
}
