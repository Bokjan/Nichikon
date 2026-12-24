import { Fragment, memo, useMemo } from 'react';
import type { Site } from '../api/client';
import { formatFullDay } from '../format';
import styles from './Comparison.module.css';
import {
  COMPARES,
  type Compare,
  type Comparison as Compared,
  columnNames,
  compareSides,
  nameOf,
  offered,
  partText,
  type Side,
  sameHours,
  sideOf,
  sideOfHours,
} from './compare';
import { KINDS, type Period, titleOf } from './period';
import type { ComparisonData, PeriodData } from './usePeriod';

interface Props {
  data: PeriodData;
  /** What the address says. The buttons go on from here. */
  chosen: Compare | null;
  choose: (compare: Compare | null) => void;
  /** The first day of the home with data, `null` as long as that is not known. */
  firstDay: string | null;
  site: Site;
}

/** The choice of another period to compare with, and what differs. Nothing for all of the time. */
export const Comparison = memo(function Comparison(props: Props) {
  const { data, chosen, choose, firstDay, site } = props;
  const { kind } = data.period;
  const choices = COMPARES[kind];
  if (choices.length === 0) return null;
  const current = offered(kind, chosen)?.value ?? null;
  return (
    <section aria-labelledby="comparison" className={styles.section}>
      <div className={styles.head}>
        <h2 id="comparison" className={styles.title}>
          比較
        </h2>
        <fieldset className={styles.choices}>
          <legend className={styles.hidden}>比べる相手</legend>
          {[{ value: null, name: 'なし' }, ...choices].map(({ value, name }) => (
            <button
              key={name}
              type="button"
              aria-pressed={value === current}
              onClick={() => value !== current && choose(value)}
            >
              {name.split(/(?=同じ)/).map((part) => (
                <Fragment key={part}>
                  {part}
                  <wbr />
                </Fragment>
              ))}
            </button>
          ))}
        </fieldset>
      </div>
      {data.comparison && (
        <Body {...{ data, firstDay, site }} comparison={data.comparison} period={data.period} />
      )}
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

function Body({ data, comparison, period, firstDay, site }: BodyProps) {
  const { other, isBefore, compare } = comparison;
  const result = useMemo(
    () => resultOf(data, comparison, site.timezone),
    [data, comparison, site.timezone],
  );
  if (other === null) return <Note>前年に2月29日はありません。</Note>;
  if (isBefore) {
    return (
      <Note>
        {titleOf(other)}の記録はありません。
        {firstDay !== null && `記録は ${formatFullDay(firstDay)}に始まりました。`}
      </Note>
    );
  }
  return (
    <>
      <p className={styles.about}>
        相手：{titleOf(other)}
        {compare === 'year' && period.kind === 'week' && '（曜日をそろえた 52 週前）'}
      </p>
      {typeof result === 'string' ? (
        <Note>{result}</Note>
      ) : (
        <>
          {result.part !== null && <p className={styles.part}>{result.part}</p>}
          <Differences {...{ period, other, compare }} compared={result.compared} />
          {result.compared.notes.map((note) => (
            <Note key={note}>{note}</Note>
          ))}
        </>
      )}
    </>
  );
}

const Note = ({ children }: { children: React.ReactNode }) => (
  <p className={styles.note}>{children}</p>
);

interface Result {
  readonly compared: Compared;
  /** Which part of both it is about, if that is not all. */
  readonly part: string | null;
}

const LOADING = '比べる値を読み込んでいます…';
const FAILED = '比べる値を取得できません。自動でもう一度試します。';

/** What differs, or in words why that cannot be said now. */
function resultOf(data: PeriodData, comparison: ComparisonData, timeZone: string): Result | string {
  const { period, summary, items } = data;
  const { other, common, compare } = comparison;
  if (other === null) return '';
  const { kind } = period;
  const names = { here: KINDS[kind].self, there: nameOf(kind, compare) };
  if (kind === 'day' && comparison.there === null) {
    // Today, which has whole hours that can be compared.
    const [mine, theirs] = [items, comparison.items];
    if (mine.value === null || mine.time === null || !theirs?.value) {
      return mine.hasFailed || theirs?.hasFailed ? FAILED : LOADING;
    }
    const same = sameHours(mine.value, theirs.value, mine.time, timeZone);
    const [here, there] = [sideOfHours(same?.here ?? []), sideOfHours(same?.there ?? [])];
    if (!same || !here || !there) return '最初の 1 時間が終わると、比べられます。';
    return {
      compared: compareSides(here, there, names),
      part: `まだ途中のため、どちらも 0時～${same.until} の分です。`,
    };
  }
  if (common === null) return '最初の 1 日が終わると、比べられます。';
  const mine = common.isWhole ? summary : comparison.here;
  const theirs = comparison.there;
  if (!mine?.value || !theirs?.value) {
    return mine?.hasFailed || theirs?.hasFailed ? FAILED : LOADING;
  }
  const [here, there]: [Side, Side] = [sideOf(mine.value), sideOf(theirs.value)];
  return {
    compared: compareSides(here, there, names),
    part: common.isWhole
      ? null
      : `まだ途中のため、どちらも ${partText(kind, common)} の分です。今日の分は含みません。`,
  };
}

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
          <td />
          <th scope="col">{here}</th>
          <th scope="col">{there}</th>
          <th scope="col">差</th>
        </tr>
      </thead>
      <tbody>
        {compared.rows.map((row) => (
          <tr key={row.name}>
            <th scope="row" data-place={row.place ?? undefined}>
              {row.name} <span className={styles.unit}>{row.unit}</span>
            </th>
            <td>{row.here}</td>
            <td>{row.there}</td>
            <td>
              <span className={styles.hidden}>{row.words}</span>
              <span aria-hidden="true" className={styles.difference}>
                {row.difference}
              </span>
              {row.percent !== null && <span className={styles.percent}> {row.percent}</span>}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
