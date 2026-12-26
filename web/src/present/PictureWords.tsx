import type { Reading } from '../api/client';
import { batteryStream, gridStream, NO_POWERS, solarStream } from '../energy/streams';
import { formatPower, sideBySide, usedPower, withUnit } from '../format';
import ui from '../ui/ui.module.css';
import { MostToday } from './beside';
import type { Large } from './pictures';

/**
 * What a picture says, for those who cannot see it. For every picture whose own texts are not the same in the same
 * order as those of the first one: it is hidden from screen readers then. The battery of a dashboard is not part of it.
 */
export function PictureWords({ reading, large }: { reading: Reading | null; large?: Large }) {
  const say = (name: string, watts: number | null) => (
    <p>{sideBySide(name, withUnit(formatPower(watts), 'kW'))}</p>
  );
  const { pv_power_w, grid_power_w, house_power_w, battery_power_w } = reading ?? NO_POWERS;
  return (
    <div className={ui.hidden}>
      {say(solarStream(pv_power_w).label, pv_power_w)}
      {large && <MostToday of="発電" watts={large.highest.solar} />}
      {reading?.output_restrained && <p>出力抑制中</p>}
      {say(gridStream(grid_power_w).label, grid_power_w)}
      {say('消費', usedPower(house_power_w))}
      {large && <MostToday of="消費" watts={large.highest.house} />}
      {say(batteryStream(battery_power_w).label, battery_power_w)}
    </div>
  );
}
