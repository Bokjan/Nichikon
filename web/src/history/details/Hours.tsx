import { useMemo } from 'react';
import { Link, useNavigate } from 'react-router';
import type { Site } from '../../api/client';
import { type ColumnLabel, HeatMap } from '../../charts/HeatMap';
import { NoCharts, RoomFor, roomFor } from '../../charts/parts';
import { type Shaded, useShades } from '../../charts/shades';
import { addDays, partsOf, withUnit } from '../../format';
import { Segments } from '../../ui/Segments';
import ui from '../../ui/ui.module.css';
import { useAddress } from '../address';
import { lengthInDays } from '../compare';
import { KINDS, type Period } from '../period';
import styles from './Details.module.css';
import { heatOf, STEPS, UNKNOWN } from './heat';
import { cellText, cellValue, heatText } from './hoursText';
import { HOURS } from './knownHours';
import { Late, Loading } from './parts';
import type { DayHours } from './useDayHours';

/** What can be shown, in the order in which it is offered. What was used is what one can change. */
const SHOWN = [
  { place: 'house', name: '消費', of: (item) => item.house_wh },
  { place: 'grid', name: '買電', of: (item) => item.bought_wh },
  { place: 'solar', name: '発電', of: (item) => item.pv_wh },
] as const satisfies readonly {
  place: Shaded;
  name: string;
  of: Parameters<typeof heatOf>[1];
}[];

const OPTIONS = SHOWN.map(({ place: value, name }) => ({ value, name }));

/** Of the cells, of the labels below them and of the legend, in rem. */
const heightOf = ({ kind }: Period) => 15 + (kind === 'week' ? 2.5 : 1.5) + 2.75;

/** How many days a large step has: about a quarter of what is there, in whole weeks if there are some. */
const pageOf = ({ kind }: Period) => (kind === 'year' ? 28 : kind === 'month' ? 7 : 2);

const ROW_LABELS = [0, 6, 12, 18, 24].map((at) => ({ at, text: withUnit(at, '時') }));

interface Props {
  period: Period;
  hours: DayHours;
  site: Site;
  shown: Shaded;
  choose: (shown: Shaded) => void;
}

/** Each hour of each day as a colour, so that one sees at which times and on which days there was a lot. */
export function Hours({ period, hours, site, shown, choose }: Props) {
  const { places, isOver, hasFailed, asOf } = hours;
  return (
    <>
      <div className={styles.bar}>
        <Segments
          className={styles.choices}
          legend="色で示す電力量"
          options={OPTIONS}
          value={shown}
          onChoose={choose}
        />
        <Late {...{ asOf, site, period }} />
        {/* The slider says the same with its keys. */}
        <p className={styles.hint} aria-hidden="true">
          <span className={styles.mouse}>クリックでその日を表示</span>
          <span className={styles.touch}>押すと、値とその日へのリンクを表示</span>
        </p>
      </div>
      {places ? (
        <Cells {...{ period, places, isOver, site, shown }} />
      ) : (
        <Loading hasFailed={hasFailed} height={heightOf(period)} />
      )}
    </>
  );
}

interface CellsProps extends Omit<Props, 'hours' | 'choose'> {
  places: NonNullable<DayHours['places']>;
  isOver: boolean;
}

function Cells({ period, places, isOver, site, shown }: CellsProps) {
  const { from } = period;
  const addressOf = useAddress(site);
  const navigate = useNavigate();
  const { name, of } = SHOWN.find(({ place }) => place === shown) ?? SHOWN[0];
  const heat = useMemo(() => heatOf(places, of), [places, of]);
  const hasUnknown = heat.cells.includes(UNKNOWN);
  const text = useMemo(
    () => heatText(from, places, of, name, hasUnknown),
    [from, places, of, name, hasUnknown],
  );
  const labels = useMemo(() => columnLabels(period), [period]);
  const [first, last] = useMemo(() => {
    const isKnown = (place: (typeof places)[number]) =>
      place.some(({ known }) => known !== 'before');
    let last = places.length - 1;
    while (last >= 0 && !places[last]?.length) last--;
    return [places.findIndex(isKnown), last];
  }, [places]);
  if (first === -1 || heat.cells.every((cell) => cell < 0)) {
    // In its first hour, a home has nothing yet.
    const isNew = !isOver && !hasUnknown;
    const text = isNew
      ? `最初の${withUnit(1, '時間')}の測定が終わると表示されます。`
      : `${name}の量が分かる時間はありません。`;
    return <NoCharts text={text} height={heightOf(period)} />;
  }
  const dateAt = (cell: number) => addDays(from, Math.floor(cell / HOURS));
  // The same hour of each day, which has two digits: that is the widest there is.
  const texts = roomFor(
    places.map((_, day) => ({ time: cellText(from, (day + 1) * HOURS - 2), rows: [] })),
  ).times;
  const addressAt = (cell: number) => addressOf({ kind: 'day', date: dateAt(cell) });
  return (
    <>
      <p className={ui.hidden}>
        {KINDS[period.kind].self}の{name}を、日と時刻ごとに色の濃さで表しています。
      </p>
      {text !== '' && <p className={styles.text}>{text}</p>}
      <HeatMap
        axis={`${period.kind} ${from}`}
        place={shown}
        cells={heat.cells}
        rows={HOURS}
        hatched={UNKNOWN}
        {...{ first, last }}
        rowLabels={ROW_LABELS}
        columnLabels={labels}
        page={pageOf(period)}
        label={`日と時刻ごとの${name}`}
        help="左右の矢印キーで日を、上下の矢印キーで時刻を選びます。Enterキーでその日を表示します。"
        describe={(cell) => {
          const { value, notes } = cellValue(places[cell] ?? [], of);
          return [cellText(from, cell), value !== null && `${name} ${value}`, ...notes]
            .filter(Boolean)
            .join('、');
        }}
        readout={(cell, isHeld, move) => {
          const { value, notes } = cellValue(places[cell] ?? [], of);
          return (
            <>
              <RoomFor texts={texts} />
              <p>{cellText(from, cell)}</p>
              {value !== null && (
                <p>
                  {name} <strong>{value}</strong>
                </p>
              )}
              {notes.map((note) => (
                <p key={note} className={styles.beside}>
                  {note}
                </p>
              ))}
              {isHeld && (
                // The keyboard has the arrows and Enter. In a year, a finger is wider than a week.
                <p className={styles.behind}>
                  <button
                    type="button"
                    className={styles.aside}
                    tabIndex={-1}
                    aria-label="前の日"
                    onClick={() => move(-1)}
                  >
                    ‹
                  </button>
                  <Link to={addressAt(cell)} tabIndex={-1}>
                    この日を表示
                  </Link>
                  <button
                    type="button"
                    className={styles.aside}
                    tabIndex={-1}
                    aria-label="次の日"
                    onClick={() => move(1)}
                  >
                    ›
                  </button>
                </p>
              )}
            </>
          );
        }}
        open={(cell) => void navigate(addressAt(cell))}
      />
      <Legend shown={shown} size={heat.size} hasUnknown={hasUnknown} />
    </>
  );
}

/** Each day of a week and the weeks of a month, by their Mondays, as below their bars, and the months of a year. */
function columnLabels(period: Period): ColumnLabel[] {
  const labels: ColumnLabel[] = [];
  const days = lengthInDays(period);
  for (let day = 0; day < days; day++) {
    const { day: number, month, weekday, weekdayName } = partsOf(addDays(period.from, day));
    if (period.kind === 'week') {
      labels.push({ from: day, to: day + 1, text: String(number), below: weekdayName });
    } else if (period.kind === 'month') {
      if (weekday === 1) labels.push({ from: day, to: day + 1, text: withUnit(number, '日') });
    } else if (number === 1) {
      const { day: length } = partsOf(addDays(period.from, day + 31));
      labels.push({ from: day, to: day + 32 - length, text: String(month) });
    }
  }
  return labels;
}

/** Which colour stands for how much. */
function Legend({ shown, size, hasUnknown }: { shown: Shaded; size: number; hasUnknown: boolean }) {
  const shades = useShades(shown);
  const digits = size % 1000 === 0 ? 0 : 1;
  const text = (step: number) => ((size * step) / 1000).toFixed(digits);
  return (
    <div className={styles.legend}>
      <p className={ui.hidden}>
        色は{withUnit(STEPS, '段階')}で、{withUnit(text(1), 'kWh')}ごとに濃くなります。最も濃い色は
        {withUnit(text(STEPS - 1), 'kWh')}以上です。
      </p>
      <p className={styles.steps} aria-hidden="true">
        {shades.map((color, step) => (
          <span key={color} className={styles.step} style={{ '--shade': color } as object}>
            {/* Where each begins. The first one begins above nothing. */}
            {step === 0 ? '0' : step > 1 && `${text(step - 1)}${step === STEPS ? '～' : ''}`}
          </span>
        ))}
        <span className={styles.unit}>kWh</span>
      </p>
      {hasUnknown && (
        <p className={styles.unknown}>
          <span className={styles.missing} aria-hidden="true" />
          測定の途切れなどで、量が分からない時間です。
        </p>
      )}
    </div>
  );
}
