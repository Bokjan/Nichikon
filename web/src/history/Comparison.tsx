import { memo, useMemo, useRef, useState } from 'react';
import type { EnergyItem, Site } from '../api/client';
import { piecesOf } from '../energy/split';
import { formatFullDay, withUnit } from '../format';
import { PLACE_ICONS } from '../layout/icons';
import { Dialog, type DialogHandle } from '../layout/Sheet';
import { SPACE } from '../noBreak';
import { Notes } from '../ui/Notes';
import { Select } from '../ui/Select';
import ui from '../ui/ui.module.css';
import styles from './Comparison.module.css';
import {
  COMPARES,
  type Compare,
  type Comparison as Compared,
  chosenName,
  columnNames,
  compareOn,
  compareSides,
  dayIn,
  isFixed,
  lengthInDays,
  longestNameOf,
  type Names,
  nameOf,
  offered,
  otherOf,
  otherTitle,
  partText,
  sameHours,
  sideOf,
} from './compare';
import { PeriodForm } from './PeriodBar';
import { beginsIn, type Days, KINDS, type Limits, type Period, periodOf, titleOf } from './period';
import type { ComparisonData, PeriodData } from './usePeriod';

interface ChoiceProps {
  period: Period;
  limits: Limits;
  /** What the address says. */
  chosen: Compare | null;
  choose: (compare: Compare | null) => void;
}

/** The choice of another period to compare with. None for all of the time. */
export function CompareSelect({ period, limits, chosen, choose }: ChoiceProps) {
  const dialog = useRef<DialogHandle>(null);
  /** How often the dialog has been closed. */
  const [count, setCount] = useState(0);
  const { kind } = period;
  const { moves, name } = KINDS[kind];
  if (!moves) return null;
  const compare = offered(kind, chosen);
  const other = compare && otherOf(period, compare);
  const moving = COMPARES[kind];
  const options = [
    { value: '', name: 'なし' },
    ...moving,
    // The one that was chosen, beside the way to another one: a phone does not tell when the same is chosen again.
    ...(compare && other && isFixed(compare)
      ? [{ value: compare, name: chosenName(other, period) }]
      : []),
    { value: ANOTHER, name: `${moves.choose}…`, isAction: true },
  ];
  // It begins with what is compared now.
  const start = other ?? otherOf(period, 'previous') ?? period;
  const form = periodOf(kind, dayIn(start, period, compare, limits));
  return (
    <>
      <Select
        name="比較"
        options={options}
        longest={longestNameOf(kind)}
        value={compare ?? ''}
        onChoose={(value) => {
          if (value === ANOTHER) dialog.current?.open();
          else choose(moving.find((one) => one.value === value)?.value ?? null);
        }}
      />
      <Dialog
        ref={dialog}
        title={`比較する${name}を選ぶ`}
        onToggle={(isOpen) => !isOpen && setCount((count) => count + 1)}
      >
        {(close) => (
          <PeriodForm
            key={`${kind} ${form.date} ${count}`}
            {...{ limits }}
            period={form}
            action="比較"
            onChoose={(date) => {
              close();
              choose(compareOn(date));
            }}
          />
        )}
      </Dialog>
    </>
  );
}

/** Stands for the choice that opens the dialog. */
const ANOTHER = 'another';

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

const LEAP_DAY = `${withUnit(2, '月')}${withUnit(29, '日')}`;

function Body({ data, comparison, period, firstDay, site }: BodyProps) {
  const { other, isBefore, isSame, compare } = comparison;
  const result = useMemo(
    () => resultOf(data, comparison, firstDay, site.timezone),
    [data, comparison, firstDay, site.timezone],
  );
  if (other === null) return <Note>前年に{LEAP_DAY}はありません。</Note>;
  if (isBefore) {
    return (
      <Note>
        {titleOf(other)}の記録はありません。
        {firstDay !== null && `記録は${formatFullDay(firstDay)}に始まりました。`}
      </Note>
    );
  }
  const { compared, part, problem } = result;
  if (isSame) {
    const { name } = KINDS[period.kind];
    return (
      <>
        <p className={styles.about}>
          表示中の{name}と同じです。比較するには、別の{name}を選んでください。
        </p>
        {/* One comes past it on the way through other periods, which have the same rows there. */}
        {compared && <Differences {...{ period, other, compare, compared, isSame }} />}
      </>
    );
  }
  const isNoted = compared?.rows.some((row) => row.isNoted);
  return (
    <>
      <p className={styles.about}>
        対象：{otherTitle(other, period, compare)}
        {compare === 'year' &&
          period.kind === 'week' &&
          `（曜日をそろえた${withUnit(52, '週前')}）`}
        {part !== null && (
          <>
            、途中のため<span className={styles.part}>{part}</span>で比較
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
            summary={isNoted ? '差を表示できない理由など' : '比較するときの注意'}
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
  { other, common, compare, isSame, items, days }: ComparisonData,
  firstDay: string | null,
  timeZone: string,
): Result {
  const { period, summary } = data;
  const { kind } = period;
  const names = { here: KINDS[kind].self, there: other ? nameOf(other, period, compare) : '' };
  /** Whether the other one is that which is not over, if any is. */
  const isLater = other !== null && other.from > period.from;
  const early = (what: string) => ({
    ...{ compared: null, part: null },
    problem: `${isLater ? `${names.there}の` : ''}最初の${what}が終わると比較できます。`,
  });
  if (other === null || common === null) return early(withUnit(1, '日'));
  if (isSame) {
    const here = summary.value && { ...NOTHING_KNOWN, energy: summary.value.energy };
    return { compared: compareSides({ here, there: null }, names), part: null, problem: null };
  }
  const isFirst = (days: Days) => beginsIn(days, firstDay);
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
    const [open, over] = isLater ? [theirs, mine] : [mine, theirs];
    if (!open?.value || open.time === null || !over?.value) return without(null);
    const same = sameHours(open.value, over.value, open.time, timeZone);
    if (!same) return early(withUnit(1, '時間'));
    const [here, there] = isLater ? [same.there, same.here] : [same.here, same.there];
    const sides = {
      here: sideOf(here, isFirst(period)),
      there: sideOf(there, isFirst(other)),
    };
    return {
      ...{ compared: compareSides(sides, partly(names, same.text, same.text)), part: same.text },
      problem: null,
    };
  }

  const { isWhole } = common;
  const [here, there] = [partText(kind, common.here), partText(kind, common.there)];
  const both = here === there ? here : `${names.here}は${here}、${names.there}は${there}`;
  const part = isWhole ? null : both;
  // Those of a day are its hours, and there is always all of it.
  const cut = (items: readonly EnergyItem[], days: Days) =>
    isWhole ? items : items.slice(0, lengthInDays(days));
  const [some, others] = [
    mine.value && cut(mine.value, common.here),
    theirs?.value ? cut(theirs.value, common.there) : null,
  ];
  // Just after midnight, the last day can be from before that.
  const isOver = (items: readonly EnergyItem[], time: number | null) => {
    const end = items.at(-1)?.end;
    return end !== undefined && time !== null && Date.parse(end) <= time;
  };
  if (!some || !others || !isOver(some, mine.time) || !isOver(others, theirs?.time ?? null)) {
    return without(part);
  }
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
  /** Whether both are the same. Then, there is only the room for what would be beside its values. */
  isSame?: boolean;
}

function Differences({ period, other, compare, compared, isSame }: DifferencesProps) {
  const [here, there] = columnNames(period, other, compare);
  return (
    <table className={styles.table}>
      <thead>
        <tr>
          {/* One unit for all of it. The shares have their own. */}
          <td className={styles.unit}>kWh</td>
          <th scope="col">
            <Name text={here} />
          </th>
          {isSame ? (
            <>
              <Room text={there} />
              <td />
            </>
          ) : (
            <>
              <th scope="col">
                <Name text={there} />
              </th>
              <th scope="col">差</th>
            </>
          )}
        </tr>
      </thead>
      <tbody>
        {compared.rows.map((row) => {
          const Icon = row.place && PLACE_ICONS[row.place];
          const value = (text: string) => (row.place === null ? <Share text={text} /> : text);
          // An amount stays as it is.
          const { number, limit } = piecesOf(row.here);
          return (
            <tr key={row.name}>
              <th scope="row" data-place={row.place ?? undefined}>
                {Icon && <Icon />}
                {row.name}
                {row.place === null && <span className={styles.unit}>%</span>}
              </th>
              <td>{value(row.here)}</td>
              {isSame ? (
                <>
                  <Room text={number + limit} />
                  {/* On the smallest phones, a percentage is on a line of its own. */}
                  <td>
                    {SPACE}
                    <span className={row.place ? styles.percent : pointsClass}>{SPACE}</span>
                  </td>
                </>
              ) : (
                <>
                  <td>{value(row.there)}</td>
                  <td>
                    <span className={ui.hidden}>{row.words}</span>
                    <span aria-hidden="true" className={styles.difference}>
                      {row.difference}
                      {row.isNoted && '※'}
                    </span>
                    {row.unit !== null && (
                      <span aria-hidden="true" className={pointsClass}>
                        {' '}
                        {row.unit}
                      </span>
                    )}
                    {row.percent !== null && <span className={styles.percent}> {row.percent}</span>}
                  </td>
                </>
              )}
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** 「99%以上」 without its unit, which is beside the name. */
function Share({ text }: { text: string }) {
  const { number, limit } = piecesOf(text);
  return (
    <>
      {number}
      {limit && <span className={styles.limit}>{limit}</span>}
    </>
  );
}

/** Of the word after the difference of two shares. */
const pointsClass = `${styles.percent} ${styles.points}`;

/** A cell without anything in it, as wide and as high as with a text. */
const Room = ({ text }: { text: string }) => (
  <td>
    {partsOf(text).map((part) => (
      <span key={part} className={`${styles.part} ${styles.room}`} data-text={part} />
    ))}
  </td>
);

const Name = ({ text }: { text: string }) =>
  partsOf(text).map((part) => (
    <span key={part} className={styles.part}>
      {part}
    </span>
  ));

/** The year, the rest, and what makes it a week. They are below each other where they do not fit on one line. */
const partsOf = (text: string) => text.split(/(?<=年)|(?<=日)(?=の週)/);
