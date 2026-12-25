import type { EnergyItem } from '../../api/client';
import { formatEnergy, sideBySide, withUnit } from '../../format';
import ui from '../../ui/ui.module.css';
import { emptyTime, fullCharges } from '../details/capacity';
import { Partial } from '../details/parts';
import { type Content, sideOfOther } from './content';
import facts from './Facts.module.css';
import { Course } from './Months';
import { Fact } from './parts';
import styles from './Report.module.css';

/** How much the battery delivered, and how it is, beside a year ago if it is still the same one. */
export function Battery({ data, period, summary, rows, limits }: Content) {
  const { energy } = summary;
  const { discharged_wh, discharge_capacity_wh: capacity, health_last: health } = energy;
  const charges = fullCharges(energy);
  const empty = emptyTime(summary);
  const states = data.battery?.value ?? [];
  const isOther = states.some((item) => item.device_replaced);
  const [ago] = data.yearAgo && sideOfOther(data.yearAgo, limits)?.energy.has_data ? states : [];
  const before = (text: (item: EnergyItem) => string | null) => {
    const value = ago && !isOther ? text(ago) : null;
    return value && sideBySide('前年', value);
  };
  const [ofCapacity, ofHealth] = [
    (item: EnergyItem) =>
      item.discharge_capacity_wh === null
        ? null
        : withUnit(formatEnergy(item.discharge_capacity_wh), 'kWh'),
    (item: EnergyItem) => (item.health_last === null ? null : withUnit(item.health_last, '%')),
  ];
  return (
    <section aria-labelledby="battery" className={ui.card} data-wide>
      <div className={ui.head}>
        <h2 id="battery" className={ui.title}>
          蓄電池
        </h2>
      </div>
      <dl className={`${facts.facts} ${facts.battery}`}>
        <Fact
          name="放電した量"
          value={discharged_wh === null ? null : withUnit(formatEnergy(discharged_wh), 'kWh')}
        >
          {charges !== null &&
            (charges === 0
              ? `満充電の${withUnit(1, '回分未満')}`
              : `満充電の約${withUnit(charges, '回分')}`)}
        </Fact>
        <Fact name="空だった時間" value={empty?.time ?? null}>
          {empty && `測定できた時間の${empty.share}`}
        </Fact>
        <Fact name="放電可能容量" value={capacity === null ? null : ofCapacity(energy)}>
          {before(ofCapacity)}
        </Fact>
        <Fact name="電池の健康度" value={health === null ? null : ofHealth(energy)}>
          {before(ofHealth)}
        </Fact>
      </dl>
      {period.kind === 'year' && <Course rows={rows} />}
      <p className={styles.note}>
        放電可能容量と電池の健康度は、機器が計算した値です。
        {ago && isOther && '機器を交換したため、前年の値は表示していません。'}
      </p>
      <Partial isPartial={summary.is_partial} />
    </section>
  );
}
