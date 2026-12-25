import { energyScale } from '../charts/axis';
import type { BarSeries } from '../charts/option';
import { AMOUNTS } from '../energy/columns';
import { formatEnergy } from '../format';
import { fitting } from './fit';
import { includesGap } from './notes';
import type { Row } from './rows';

/** What was generated and used. The rest is one step away, and would cover all of such small bars. */
const [SOLAR, HOUSE] = AMOUNTS;
export const PAIR = [SOLAR, HOUSE] as const;

/** A value of the bars, which are in kWh. */
export const writeKwh = (value: number) => formatEnergy(Math.round(value * 1000));

/** Two bars for each day or month, in kWh, and the scale that fits those of usual ones. */
export function pairOf(rows: readonly Row[]) {
  const isSummed = rows.map(({ item }) => includesGap(item));
  const isOpen = rows.at(-1)?.isOpen ?? false;
  const lists = PAIR.map(({ of }) => {
    // What the house uses is calculated, and can be negative by a few Wh.
    const values = rows.map(({ item }) => {
      const value = of(item);
      return value && Math.max(value, 0);
    });
    return { values, isSummed, isOpen };
  });
  const series = PAIR.map(
    ({ place }, index): BarSeries => ({
      color: `--${place}`,
      values: lists[index]?.values.map((value) => value && value / 1000) ?? [],
    }),
  );
  return { series, scale: fitting(lists, (lists) => energyScale(lists)) };
}
