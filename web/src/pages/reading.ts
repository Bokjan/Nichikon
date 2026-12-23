import type { Reading } from '../api/client';

interface Row {
  name: string;
  text: string;
}

/** The newest values in words. A stand-in until the screen has its picture of the power flow. */
export function describeReading(reading: Reading): Row[] {
  const { pv_power_w, house_power_w, grid_power_w, battery_power_w, soc_percent } = reading;
  return [
    { name: '太陽光', text: formatPower(pv_power_w) },
    { name: '家庭', text: formatPower(house_power_w) },
    {
      name: directionOf(grid_power_w, { positive: '売電', negative: '買電', none: '系統' }),
      text: formatPower(grid_power_w),
    },
    {
      name: directionOf(battery_power_w, { positive: '充電', negative: '放電', none: '蓄電池' }),
      text: formatPower(battery_power_w),
    },
    { name: '残量', text: soc_percent === null ? '－' : `${soc_percent} %` },
  ];
}

/** Always in kW with two decimals. The direction is said by the name, so there is no sign. */
export function formatPower(watts: number | null): string {
  return watts === null ? '－' : `${(Math.abs(watts) / 1000).toFixed(2)} kW`;
}

/** What is shown as 0.00 kW has no direction. */
function directionOf(
  watts: number | null,
  names: { positive: string; negative: string; none: string },
): string {
  if (watts === null || Math.abs(watts) < 5) return names.none;
  return watts > 0 ? names.positive : names.negative;
}

/**
 * Time of day at the site, wherever the user is. In UTC, and marked as such, if this browser does
 * not know the time zone. The server does the same with one that it does not know.
 */
export function formatTime(time: string, timeZone: string): string {
  const format = (timeZone: string) =>
    new Intl.DateTimeFormat('ja-JP', { timeZone, timeStyle: 'medium' }).format(new Date(time));
  try {
    return format(timeZone);
  } catch {
    return `${format('UTC')} UTC`;
  }
}
