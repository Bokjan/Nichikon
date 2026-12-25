import { memo, useMemo } from 'react';
import { Link, useNavigate } from 'react-router';
import type { Site } from '../api/client';
import { energyScale } from '../charts/axis';
import { BarProbe } from '../charts/BarProbe';
import { missingIn } from '../charts/BarStack';
import { CutBars } from '../charts/CutBars';
import { cutIn, limitOf } from '../charts/cut';
import { CUT_HEIGHT, leftAt, NO_HOURS_HEIGHT, PLOT, topAt, widthOf } from '../charts/geometry';
import { Missing } from '../charts/Missing';
import type { BarSeries } from '../charts/option';
import {
  inWords,
  type Key,
  Legend,
  NoCharts,
  Readout,
  Remarks,
  roomFor,
  type Row as Value,
} from '../charts/parts';
import { AMOUNTS } from '../energy/columns';
import { formatDay, formatEnergy, partsOf, sideBySide, withUnit } from '../format';
import { fitting } from '../history/fit';
import { gapNotes } from '../history/gaps';
import { hasEnergy, includesGap, MARKS, type Mark } from '../history/notes';
import { addressOf } from '../history/period';
import { isMissing, NAMES, type Row } from '../history/rows';
import { Notes } from '../ui/Notes';
import ui from '../ui/ui.module.css';
import { asOfText } from './cards';
import styles from './LastDays.module.css';
import { type RecentData, WEEK } from './recent';

/** What was generated and used. The rest is one step away, and would cover all of such small bars. */
const [SOLAR, HOUSE] = AMOUNTS;
const SHOWN = [SOLAR, HOUSE] as const;
const KEYS: readonly Key[] = SHOWN.map(({ place, name }) => ({ place, name }));

const TITLE = `最近の${withUnit(WEEK, '日間')}`;
/** Of the bars, in rem, at the least. */
const HEIGHT = 5;

interface Props {
  recent: RecentData;
  site: Site;
}

/** What was generated and used on each of the last days. */
export const LastDays = memo(function LastDays({ recent, site }: Props) {
  const { value, asOf, hasFailed } = recent;
  const hasBars = value?.week.some(({ item }) => hasEnergy(item)) ?? false;
  const failure = hasFailed ? `${TITLE}の値を取得できません。自動でもう一度試します。` : '';
  return (
    <section aria-labelledby="week" className={`${ui.card} ${styles.card}`}>
      <div className={ui.head}>
        <h2 id="week" className={ui.title}>
          {TITLE}
        </h2>
        {asOf !== null && <p className={ui.remark}>{asOfText(asOf, site)}</p>}
        <div className={styles.legend}>
          <Legend keys={KEYS} unit="kWh" isOfBars />
        </div>
      </div>
      {value && hasBars ? (
        <Bars rows={value.week} site={site} />
      ) : (
        <NoCharts
          text={value ? `${TITLE}の測定値はありません。` : failure}
          height={HEIGHT}
          isFilling
        />
      )}
    </section>
  );
});

function Bars({ rows, site }: { rows: readonly Row[]; site: Site }) {
  const navigate = useNavigate();
  const count = rows.length;
  const first = rows.findIndex(({ isBefore }) => !isBefore);
  const { series, scale } = useMemo(() => barsOf(rows), [rows]);
  const cuts = cutIn(series, scale);
  const [top, bottom] = [cuts.length > 0 ? CUT_HEIGHT : PLOT.top, NO_HOURS_HEIGHT];
  const marks = Array.from(
    { length: Math.round(scale.max / scale.interval) + 1 },
    (_, index) => index * scale.interval,
  );

  const isToday = (index: number) => index === count - 1;
  const nameAt = (index: number) => {
    const date = rows[index]?.date ?? '';
    return isToday(index) ? '今日（途中）' : formatDay(date);
  };
  const addressAt = (index: number) => {
    const row = rows[index];
    if (!row || row.isBefore) return null;
    // Without its date, it is still today after midnight.
    return addressOf(site.id, { kind: 'day', date: isToday(index) ? null : row.date });
  };
  const valuesAt = (index: number): Value[] => {
    const row = rows[index];
    if (!row || isMissing(row)) return [];
    return SHOWN.map(({ place, name, of }) => ({
      ...{ place, name, value: withUnit(formatEnergy(of(row.item)), 'kWh') },
    }));
  };
  const remarksAt = (index: number) => {
    const row = rows[index];
    if (!row) return [];
    if (isMissing(row)) return ['測定値がありません。'];
    return row.marks.map((mark) => `＊${MARKS[mark]}`);
  };
  const readingAt = (index: number) => ({ time: nameAt(index), rows: valuesAt(index) });
  const room = roomFor(rows.map((_, index) => readingAt(index)));
  const notes = notesOn(rows);
  return (
    <>
      <p className={ui.hidden}>{withUnit(nameAt(first), 'から')}今日までの、日ごとの電力量。</p>
      <BarProbe
        axis={rows[0]?.date ?? ''}
        {...{ count, first, bottom }}
        last={count - 1}
        left={PLOT.left}
        page={count}
        label="日ごとの値"
        help="矢印キーで日を選びます。Enterキーでその日の履歴を表示します。"
        describe={(index) =>
          [nameAt(index), ...valuesAt(index).map((row) => inWords(row)), ...remarksAt(index)].join(
            '、',
          )
        }
        readout={(index, isHeld) => {
          const address = addressAt(index);
          return (
            <>
              <Readout {...readingAt(index)} room={room} isOfBars />
              <Remarks texts={remarksAt(index)} />
              {isHeld && address !== null && (
                // The keyboard has Enter, and the names of the days are links for everybody.
                <Link to={address} tabIndex={-1} className={styles.behind}>
                  この日の履歴を表示
                </Link>
              )}
            </>
          );
        }}
        open={(index) => {
          const address = addressAt(index);
          if (address !== null) void navigate(address);
        }}
        canOpen={(index) => addressAt(index) !== null}
        isFilling
      >
        {(selected) => (
          <div className={styles.plot} style={{ minHeight: `${HEIGHT}rem` }}>
            {marks.map((value) => (
              <span
                key={value}
                className={styles.line}
                style={{ top: topAt(1 - value / scale.max, top, bottom), left: leftAt(0) }}
                data-zero={value === 0 || undefined}
                aria-hidden="true"
              >
                <span className={styles.number}>{value}</span>
              </span>
            ))}
            {missingIn(series, first).map(({ from, to }) => (
              <Missing
                key={from}
                {...{ from: from / count, to: to / count, left: PLOT.left }}
                {...{ top: `${top}rem`, bottom: `${bottom}rem` }}
              />
            ))}
            {rows.map(({ date }, index) => (
              <div
                key={date}
                className={styles.place}
                style={{
                  ...{ left: leftAt(index / count), width: widthOf(1 / count) },
                  ...{ top: `${top}rem`, bottom: `${bottom}rem` },
                }}
              >
                {series.map((one) => {
                  const value = one.values[index] ?? 0;
                  const limit = limitOf(one, scale);
                  return (
                    <span
                      key={one.color}
                      className={styles.bar}
                      data-cut={value > limit || undefined}
                      style={{
                        height: `${(Math.min(value, limit) / limit) * 100}%`,
                        background: `var(${one.color})`,
                      }}
                    />
                  );
                })}
              </div>
            ))}
            {cuts.length > 0 && (
              <CutBars
                {...{ cuts, count, top, bottom, selected }}
                left={PLOT.left}
                write={(value) => formatEnergy(Math.round(value * 1000))}
                hasKeys
              />
            )}
          </div>
        )}
      </BarProbe>
      <ol className={styles.labels} aria-label={`${TITLE}の日`}>
        {rows.map(({ date, marks }, index) => {
          const { day, weekdayName } = partsOf(date ?? '');
          const address = addressAt(index);
          const text = isToday(index) ? '今日' : sideBySide(String(day), weekdayName);
          const label = isToday(index) ? '今日' : formatDay(date ?? '');
          return (
            <li key={date} style={{ left: leftAt(index / count), width: widthOf(1 / count) }}>
              {address === null ? (
                <span>{text}</span>
              ) : (
                <Link
                  to={address}
                  tabIndex={-1}
                  aria-label={`${label}の履歴を表示`}
                  data-today={isToday(index) || undefined}
                >
                  <span className={styles.name}>
                    {text}
                    {marks.length > 0 && <span className={styles.mark}>＊</span>}
                  </span>
                </Link>
              )}
            </li>
          );
        })}
      </ol>
      <Notes
        notes={notes}
        sign="＊"
        summary={`値に注意が必要な日があります（${withUnit(notes.length, '件')}）`}
      />
    </>
  );
}

/** The two bars of each day, in kWh, and the scale that fits those of usual days. */
function barsOf(rows: readonly Row[]) {
  const isSummed = rows.map(({ item }) => includesGap(item));
  const isOpen = rows.at(-1)?.isOpen ?? false;
  const lists = SHOWN.map(({ of }) => {
    // What the house uses is calculated, and can be negative by a few Wh.
    const values = rows.map(({ item }) => {
      const value = of(item);
      return value && Math.max(value, 0);
    });
    return { values, isSummed, isOpen };
  });
  const series = SHOWN.map(
    ({ place }, index): BarSeries => ({
      color: `--${place}`,
      values: lists[index]?.values.map((value) => value && value / 1000) ?? [],
    }),
  );
  return { series, scale: fitting(lists, (lists) => energyScale(lists)) };
}

/** Of these, `gapNotes` already speaks. */
const OF_GAPS: readonly Mark[] = ['includes_gap', 'lacks_end'];

/** What has to be known about some of the days. */
function notesOn(rows: readonly Row[]): string[] {
  return [
    ...gapNotes(rows, 'day', 'この期間', '日').map(({ text }) => text),
    ...rows.flatMap(({ date, marks }) =>
      marks
        .filter((mark) => !OF_GAPS.includes(mark))
        .map((mark) => `${NAMES.day.short(date ?? '')}：${MARKS[mark]}`),
    ),
  ];
}
