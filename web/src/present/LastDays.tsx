import { memo, useMemo } from 'react';
import { Link, useNavigate } from 'react-router';
import type { Site } from '../api/client';
import { BarProbe } from '../charts/BarProbe';
import { leftAt, NO_HOURS_HEIGHT, PLOT, widthOf } from '../charts/geometry';
import { PlainBars } from '../charts/PlainBars';
import {
  inWords,
  Legend,
  NoCharts,
  Readout,
  Remarks,
  roomFor,
  type Row as Value,
} from '../charts/parts';
import { hasEnergy } from '../energy/columns';
import { formatDay, formatEnergy, partsOf, withUnit } from '../format';
import { gapNotes } from '../history/gaps';
import { MARKS, type Mark } from '../history/notes';
import { PAIR, pairOf, writeKwh } from '../history/pair';
import { addressOf } from '../history/period';
import { isMissing, NAMES, type Row } from '../history/rows';
import { Notes } from '../ui/Notes';
import ui from '../ui/ui.module.css';
import { asOfText } from './cards';
import styles from './LastDays.module.css';
import { type RecentData, WEEK } from './recent';

const TITLE = `最近の${withUnit(WEEK, '日間')}`;
/** Of the bars, in rem, at the least. */
const HEIGHT = 5;

interface Props {
  recent: RecentData;
  site: Site;
  /** Today ends with the last reading, which was some time ago. */
  isStale: boolean;
}

/** What was generated and used on each of the last days. */
export const LastDays = memo(function LastDays({ recent, site, isStale }: Props) {
  const { value, asOf, hasFailed } = recent;
  const hasBars = value?.week.some(({ item }) => hasEnergy(item)) ?? false;
  const failure = hasFailed ? `${TITLE}の値を取得できません。自動でもう一度試します。` : '';
  return (
    <section
      aria-labelledby="week"
      className={`${ui.card} ${styles.card}`}
      data-coming={value === null || undefined}
      data-tall
    >
      <div className={ui.head}>
        <h2 id="week" className={ui.title}>
          {TITLE}
        </h2>
        {asOf !== null && <p className={ui.remark}>{asOfText(asOf, site)}</p>}
        <div className={styles.legend}>
          <Legend keys={PAIR} unit="kWh" isOfBars />
        </div>
      </div>
      {value && hasBars ? (
        <Bars rows={value.week} site={site} isOld={isStale || asOf !== null} />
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

interface BarsProps {
  rows: readonly Row[];
  site: Site;
  /** Today is not up to now. */
  isOld: boolean;
}

function Bars({ rows, site, isOld }: BarsProps) {
  const navigate = useNavigate();
  const count = rows.length;
  const first = rows.findIndex(({ isBefore }) => !isBefore);
  const { series, scale } = useMemo(() => pairOf(rows), [rows]);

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
    return PAIR.map(({ place, name, of }) => ({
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
        {...{ count, first }}
        bottom={NO_HOURS_HEIGHT}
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
          <PlainBars
            {...{ series, scale, first, selected }}
            height={HEIGHT}
            pale={isOld ? count - 1 : null}
            write={writeKwh}
          />
        )}
      </BarProbe>
      <ol className={styles.labels} aria-label={`${TITLE}の日`}>
        {rows.map(({ date, marks }, index) => {
          const { day, weekdayName } = partsOf(date ?? '');
          const address = addressAt(index);
          const label = isToday(index) ? '今日' : formatDay(date ?? '');
          return (
            <li key={date} style={{ left: leftAt(index / count), width: widthOf(1 / count) }}>
              {address === null ? (
                <span>
                  {day} <span>{weekdayName}</span>
                </span>
              ) : (
                <Link
                  to={address}
                  tabIndex={-1}
                  aria-label={`${label}の履歴を表示`}
                  data-today={(isToday(index) && !isOld) || undefined}
                >
                  <span className={styles.name}>
                    {isToday(index) ? (
                      '今日'
                    ) : (
                      <>
                        {day} <span>{weekdayName}</span>
                      </>
                    )}
                    {marks.length > 0 && <span className={styles.mark}>＊</span>}
                  </span>
                </Link>
              )}
            </li>
          );
        })}
      </ol>
      <Notes notes={notes} sign="＊" summary="注意が必要な値があります" />
    </>
  );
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
