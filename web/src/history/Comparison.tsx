import { memo, useMemo } from 'react';
import type { EnergyItem, Site } from '../api/client';
import { formatFullDay, tight, withUnit } from '../format';
import { PLACE_ICONS } from '../layout/icons';
import { Notes } from '../ui/Notes';
import { Select } from '../ui/Select';
import ui from '../ui/ui.module.css';
import styles from './Comparison.module.css';
import {
  COMPARES,
  type Compare,
  type Comparison as Compared,
  columnNames,
  compareSides,
  lengthInDays,
  type Names,
  nameOf,
  offered,
  otherTitle,
  partText,
  sameHours,
  sideOf,
} from './compare';
import { type Days, KINDS, type Kind, type Period, titleOf } from './period';
import type { ComparisonData, PeriodData } from './usePeriod';

interface ChoiceProps {
  kind: Kind;
  /** What the address says. */
  chosen: Compare | null;
  choose: (compare: Compare | null) => void;
}

/** The choice of another period to compare with. None for all of the time. */
export function CompareSelect({ kind, chosen, choose }: ChoiceProps) {
  const choices = COMPARES[kind];
  if (choices.length === 0) return null;
  return (
    <Select
      name="比較"
      options={[{ value: '', name: 'なし' }, ...choices]}
      value={offered(kind, chosen)?.value ?? ''}
      onChoose={(name) => choose(choices.find(({ value }) => value === name)?.value ?? null)}
    />
  );
}

interface Props {
  data: PeriodData;
  /** The first day of the home with data, `null` as long as that is not known. */
  firstDay: string | null;
  site: Site;
}

/** What differs from the other period, if there is one. */
export const Comparison = memo(function Comparison({ data, firstDay, site }: Props) {
  if (!data.comparison) return null;
  return (
    <section aria-labelledby="comparison" className={styles.section}>
      <h2 id="comparison" className={ui.title}>
        比較
      </h2>
      <Body {...{ data, firstDay, site }} comparison={data.comparison} period={data.period} />
    </section>
  );
});

interface BodyProps {
  data: PeriodData;
  comparison: ComparisonData;
  period: Period;
  firstDay: string | null;
  site: Site;
}

const LEAP_DAY = `${tight(2, '月')}${tight(29, '日')}`;

function Body({ data, comparison, period, firstDay, site }: BodyProps) {
  const { other, isBefore, compare } = comparison;
  const result = useMemo(
    () => resultOf(data, comparison, firstDay, site.timezone),
    [data, comparison, firstDay, site.timezone],
  );
  if (other === null) return <Note>前年に{LEAP_DAY}はありません。</Note>;
  if (isBefore) {
    return (
      <Note>
        {titleOf(other)}の記録はありません。
        {firstDay !== null && `記録は ${formatFullDay(firstDay)}に始まりました。`}
      </Note>
    );
  }
  const { compared, part, problem } = result;
  const isNoted = compared?.rows.some((row) => row.isNoted);
  return (
    <>
      <p className={styles.about}>
        対象：{otherTitle(other, period, compare)}
        {compare === 'year' &&
          period.kind === 'week' &&
          `（曜日をそろえた ${withUnit(52, '週前')}）`}
        {part !== null && (
          <>
            、途中のため <span className={styles.part}>{part}</span>で比較
          </>
        )}
      </p>
      {problem !== null && <Note>{problem}</Note>}
      {compared && (
        <>
          <Differences {...{ period, other, compare, compared }} />
          <Notes
            notes={compared.notes}
            // Beside each difference that is not there, so that it leads here.
            {...(isNoted && { sign: '※' })}
            summary={
              <>
                {isNoted ? '差を表示できない理由など' : '比較するときの注意'}（
                {withUnit(compared.notes.length, '件')}）
              </>
            }
          />
        </>
      )}
    </>
  );
}

const Note = ({ children }: { children: React.ReactNode }) => (
  <p className={styles.note}>{children}</p>
);

interface Result {
  /** `null` if there is nothing that can be compared yet. Without the values as long as they are not there. */
  readonly compared: Compared | null;
  /** Which part of both it is about, if that is not all. */
  readonly part: string | null;
  readonly problem: string | null;
}

/** What differs, or in words why that cannot be said now. */
function resultOf(
  data: PeriodData,
  { other, common, compare, items, days }: ComparisonData,
  firstDay: string | null,
  timeZone: string,
): Result {
  const { period, summary } = data;
  const { kind } = period;
  const names = { here: KINDS[kind].self, there: nameOf(kind, compare) };
  const early = (what: string) => ({
    ...{ compared: null, part: null, problem: `最初の ${what}が終わると比較できます。` },
  });
  if (other === null || common === null) return early(withUnit(1, '日'));
  const isFirst = ({ from, to }: Days) => firstDay !== null && from <= firstDay && firstDay < to;
  const [mine, theirs] = [days?.here ?? data.items, days?.there ?? items];

  /** The same rows without what is not known, so that nothing moves when it comes. */
  const without = (part: string | null): Result => {
    const problem =
      mine.hasFailed || theirs?.hasFailed
        ? '比較する値を取得できません。自動でもう一度試します。'
        : null;
    const energy = common.by === 'days' && common.isWhole ? summary.value?.energy : undefined;
    // The values of the period itself are only here.
    const here = energy ? { ...NOTHING_KNOWN, energy } : null;
    return { compared: compareSides({ here, there: null }, names), part, problem };
  };

  if (common.by === 'hours') {
    if (mine.value === null || mine.time === null || !theirs?.value) return without(null);
    const same = sameHours(mine.value, theirs.value, mine.time, timeZone);
    if (!same) return early(withUnit(1, '時間'));
    const sides = {
      here: sideOf(same.here, isFirst(period)),
      there: sideOf(same.there, isFirst(other)),
    };
    return {
      ...{ compared: compareSides(sides, partly(names, same.text, same.text)), part: same.text },
      problem: null,
    };
  }

  const { isWhole } = common;
  const [here, there] = [partText(kind, common.here), partText(kind, common.there)];
  const both = here === there ? here : `${names.here}は ${here}、${names.there}は ${there}`;
  const part = isWhole ? null : both;
  // Those of a day are its hours, and there is always all of it.
  const cut = (items: readonly EnergyItem[], days: Days) =>
    isWhole ? items : items.slice(0, lengthInDays(days));
  const [some, others] = [
    mine.value && cut(mine.value, common.here),
    theirs?.value ? cut(theirs.value, common.there) : null,
  ];
  // Just after midnight, the last day can be from before that.
  const end = some?.at(-1)?.end;
  const isOver = end !== undefined && mine.time !== null && Date.parse(end) <= mine.time;
  if (!some || !others || !isOver) return without(part);
  return {
    compared: compareSides(
      { here: sideOf(some, isFirst(common.here)), there: sideOf(others, isFirst(common.there)) },
      isWhole ? names : partly(names, here, there),
    ),
    ...{ part, problem: null },
  };
}

/** What is said about a part of a period must not sound as if it were about all of it. */
const partly = (names: Names, here: string, there: string): Names => ({
  here: `${names.here}（${here}）`,
  there: `${names.there}（${there}）`,
});

const NOTHING_KNOWN = { before: 0, late: 0, cut: 0, lost: 0, untraced: 0, partial: [] };

interface DifferencesProps {
  period: Period;
  other: Period;
  compare: Compare;
  compared: Compared;
}

function Differences({ period, other, compare, compared }: DifferencesProps) {
  const [here, there] = columnNames(period, other, compare);
  return (
    <table className={styles.table}>
      <thead>
        <tr>
          {/* One unit for all of it. The shares have their own. */}
          <td className={styles.unit}>kWh</td>
          <th scope="col">{here}</th>
          <th scope="col">{there}</th>
          <th scope="col">差</th>
        </tr>
      </thead>
      <tbody>
        {compared.rows.map((row) => {
          const Icon = row.place && PLACE_ICONS[row.place];
          return (
            <tr key={row.name}>
              <th scope="row" data-place={row.place ?? undefined}>
                {Icon && <Icon />}
                {row.name}
                {row.place === null && <span className={styles.unit}> %</span>}
              </th>
              <td>{row.here}</td>
              <td>{row.there}</td>
              <td>
                <span className={ui.hidden}>{row.words}</span>
                <span aria-hidden="true" className={styles.difference}>
                  {row.difference}
                  {row.isNoted && '※'}
                </span>
                {row.percent !== null && <span className={styles.percent}> {row.percent}</span>}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
