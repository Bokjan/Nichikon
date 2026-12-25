import { useMemo } from 'react';
import { useNavigate } from 'react-router';
import type { EnergyItem, Site } from '../../api/client';
import { energyScale, PERCENT_SCALE, type Scale } from '../../charts/axis';
import { BarStack, type BarsOf } from '../../charts/BarStack';
import { leftAt, PLOT, widthOf } from '../../charts/geometry';
import { type Reading, Readout, roomFor } from '../../charts/parts';
import { limitsOf } from '../../energy/power';
import { formatEnergy, formatPercent, partsOf, withUnit } from '../../format';
import { useAddress } from '../address';
import { levelOf } from '../Bars';
import { KINDS, type Limits } from '../period';
import { addressBehind, NAMES, rowsOf } from '../rows';
import type { PeriodData } from '../usePeriod';
import { capacityCourseOf, emptyTime, healthCourseOf, noEfficiencyText } from './capacity';
import styles from './Details.module.css';
import { Fact, Loading, Partial } from './parts';

interface Props {
  data: PeriodData;
  limits: Limits;
  site: Site;
}

/** The charge of the battery, how long it was empty, and how well it does. */
export function Battery({ data, limits, site }: Props) {
  const { period, summary: part } = data;
  const { value: summary, time, hasFailed } = part;
  if (!summary) return <Loading hasFailed={hasFailed} height={12} />;
  const { soc_min, soc_max, efficiency_percent, no_efficiency, energy, is_partial } = summary;
  const empty = emptyTime(summary);
  const isOver = time !== null && limitsOf(energy).end <= time;
  const { discharge_capacity_wh: capacity, health_last: health } = energy;
  return (
    <>
      <dl className={styles.facts}>
        <Fact
          name="残量の範囲"
          value={
            soc_min === null || soc_max === null
              ? null
              : `${withUnit(soc_min, '%')}～${withUnit(soc_max, '%')}`
          }
        />
        <Fact
          name="空だった時間"
          value={empty?.time ?? null}
          about={empty && `測定できた時間の ${empty.share}です。`}
        />
        {/* In a day, a battery is never charged as often as that needs. */}
        {period.kind !== 'day' && (
          <Fact
            name="充放電の効率"
            value={
              efficiency_percent === null ? null : withUnit(efficiency_percent.toFixed(1), '%')
            }
            about={
              no_efficiency === null
                ? '充電した量のうち、放電した分とまだ残っている分の割合です。変化を見るための目安です。'
                : noEfficiencyText(no_efficiency, isOver)
            }
          />
        )}
        <Fact
          name="放電可能容量"
          value={capacity === null ? null : withUnit(formatEnergy(capacity), 'kWh')}
          about="満充電から使える電力量です（期間内の最大）。機器が計算した値で、実際に測ったものではありません。"
        />
        <Fact
          name="電池の健康度"
          value={health === null ? null : withUnit(health, '%')}
          about={<>機器が計算した値です（期間内の最後）。100&nbsp;% は劣化がない状態です。</>}
        />
      </dl>
      {(period.kind === 'year' || period.kind === 'all') && data.items.value && (
        <>
          <Course quantity={CAPACITY} {...{ data, limits, site }} />
          <Course quantity={HEALTH} {...{ data, limits, site }} />
        </>
      )}
      <Partial isPartial={is_partial} />
    </>
  );
}

const HEIGHT = 7;

/** Something of the battery that changes slowly. */
interface Quantity {
  readonly name: string;
  readonly unit: string;
  /** How much of what is stored makes one unit. */
  readonly factor: number;
  readonly courseOf: (items: readonly EnergyItem[]) => ReturnType<typeof capacityCourseOf>;
  /** From 0, so that a small loss does not look dramatic. */
  readonly scaleOf: (values: readonly (number | null)[]) => Scale;
  readonly textOf: (value: number | null) => string;
}

const CAPACITY: Quantity = {
  ...{ name: '放電可能容量', unit: 'kWh', factor: 1000 },
  courseOf: capacityCourseOf,
  scaleOf: (values) => energyScale([values]),
  textOf: (value) => withUnit(formatEnergy(value), 'kWh'),
};

const HEALTH: Quantity = {
  ...{ name: '電池の健康度', unit: '%', factor: 1 },
  courseOf: healthCourseOf,
  scaleOf: () => PERCENT_SCALE,
  textOf: (value) => withUnit(formatPercent(value), '%'),
};

/** What it was in each month of a year, or in each year. */
function Course({ quantity, data, limits, site }: Props & { quantity: Quantity }) {
  const { name, unit: measure, factor, courseOf, scaleOf, textOf } = quantity;
  const { period, items } = data;
  const addressOf = useAddress(site);
  const navigate = useNavigate();
  const rows = useMemo(
    () => rowsOf(period, items.value ?? [], items.time ?? 0, limits.first, site.timezone),
    [period, items.value, items.time, limits.first, site.timezone],
  );
  const course = useMemo(() => courseOf(rows.map(({ item }) => item)), [courseOf, rows]);
  const charts = useMemo((): BarsOf[] => {
    const values = course?.values ?? [];
    return [
      {
        keys: [{ place: 'battery', name }],
        ...{ unit: measure, height: HEIGHT, write: String },
        series: [{ color: '--battery', values: values.map((value) => value && value / factor) }],
        scaleOf: () => scaleOf(values),
      },
    ];
  }, [course, name, measure, factor, scaleOf]);
  const unit = period.kind === 'all' ? 'year' : 'month';
  if (!course) return null;
  const count = period.kind === 'all' ? rows.length : 12;
  const nameOf = (index: number) => NAMES[unit].short(rows[index]?.date ?? '');
  const valueAt = (index: number) => textOf(course.values[index] ?? null);
  const addressAt = (index: number) => {
    const date = rows[index]?.date;
    return date ? addressBehind(period, date, addressOf, limits) : null;
  };
  const readingAt = (index: number): Reading => ({
    time: nameOf(index),
    rows: [{ place: 'battery', name, value: valueAt(index) }],
  });
  const room = roomFor(rows.map((_, index) => readingAt(index)));
  return (
    <div className={styles.course}>
      <BarStack
        axis={`${name} ${period.kind} ${period.from}`}
        {...{ charts, count }}
        first={course.first}
        last={course.last}
        lines={NO_LINES}
        left={PLOT.left}
        present={null}
        label={name}
        help={`矢印キーで${KINDS[unit].name}を選びます。Enter キーでその${KINDS[unit].name}を表示します。`}
        page={3}
        describe={(index) => `${nameOf(index)}、${name} ${valueAt(index)}`}
        readout={(index) => <Readout {...readingAt(index)} room={room} isOfBars />}
        open={(index) => {
          const address = addressAt(index);
          if (address !== null) void navigate(address);
        }}
        canOpen={(index) => addressAt(index) !== null}
      />
      <p className={styles.columns} aria-hidden="true">
        {Array.from({ length: count }, (_, index) => {
          const date = rows[index]?.date;
          const text = period.kind === 'all' ? date && partsOf(date).year : index + 1;
          return (
            <span
              // biome-ignore lint/suspicious/noArrayIndexKey: that is what they are
              key={index}
              data-level={unit === 'year' ? levelOf(unit, '', index, count) : 0}
              style={{ left: leftAt(index / count), width: widthOf(1 / count) }}
            >
              {text}
            </span>
          );
        })}
      </p>
      <p className={styles.note}>
        {nameOf(course.first)}は {valueAt(course.first)}、{nameOf(course.last)}は{' '}
        {valueAt(course.last)}でした。{course.hasOther && '途中で機器を交換しています。'}
      </p>
    </div>
  );
}

const NO_LINES: readonly number[] = [];
