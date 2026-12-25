import { act, renderHook } from '@testing-library/react';
import { expect, it } from 'vitest';
import type { Key } from './parts';
import { type KeyId, PALE, useOff, useSwitches, visibleIn } from './switches';

const GRID = {
  keys: [
    { place: 'sold', name: '売電', side: 'up' },
    { place: 'grid', name: '買電', side: 'down' },
  ] as const satisfies readonly Key[],
  unit: 'kW',
};
const COMPARED = { ...GRID, pale: { place: 'grid', name: '前日' } } as const;
const POWER = {
  keys: [
    { place: 'solar', name: '発電' },
    { place: 'house', name: '消費' },
  ] as const satisfies readonly Key[],
  unit: 'kW',
};

/** Some switches, of which each chart asks for its own. */
function use() {
  const { result } = renderHook(() => {
    const switches = useSwitches();
    return {
      switches,
      grid: useOff(GRID, switches),
      compared: useOff(COMPARED, switches),
      power: useOff(POWER, switches),
      energy: useOff(ENERGY, switches),
    };
  });
  const press = (chart: Parameters<typeof useOff>[0], id: KeyId) =>
    act(() => result.current.switches.press(chart, id));
  return { result, press };
}
const ENERGY = { ...POWER, unit: 'kWh' };

it('switches a key off and on again, in its own chart only', () => {
  const { result, press } = use();
  const { power } = result.current;
  press(GRID, 'sold');
  expect(result.current.grid).toEqual(['sold']);
  // The same object, so that nothing is drawn again there.
  expect(result.current.power).toBe(power);
  press(POWER, 'house');
  expect([result.current.power, result.current.energy]).toEqual([['house'], []]);
  press(GRID, 'sold');
  expect(result.current.grid).toEqual([]);
});

it('leaves the last key on', () => {
  const { result, press } = use();
  press(GRID, 'sold');
  press(GRID, 'grid');
  expect(result.current.grid).toEqual(['sold']);
});

it('keeps what was chosen for another period, and never leaves a chart empty without it', () => {
  const { result, press } = use();
  press(COMPARED, PALE);
  expect([result.current.compared, result.current.grid]).toEqual([[PALE], []]);
  press(GRID, 'sold');
  expect(result.current.compared).toEqual([PALE, 'sold']);
  press(COMPARED, PALE);
  press(COMPARED, 'grid');
  expect(result.current.compared).toEqual(['sold', 'grid']);
  // Only the other period was left. Without that, there is everything again.
  expect(result.current.grid).toEqual([]);
});

it('tells which lines and bars are visible', () => {
  const line = { color: '--grid', above: '--sold' };
  const lines = { ...COMPARED, series: [line, { ...line, isPale: true }] };
  const visible = (off: KeyId[]) => {
    const { has, side } = visibleIn(lines, off);
    return [has, side];
  };
  expect(visible([])).toEqual([[true, true], null]);
  // A single line for both directions stays, and the scale leaves out one of them.
  expect(visible(['sold'])).toEqual([[true, true], 'down']);
  expect(visible(['grid'])).toEqual([[true, true], 'up']);
  expect(visible([PALE])).toEqual([[true, false], null]);
  expect(visible(['sold', 'grid'])).toEqual([[false, true], null]);
  // Along 0 as well, nothing has the colour of what is off.
  const colorsOf = (off: KeyId[]) =>
    visibleIn(lines, off).series.map(({ color, above }) => [color, above]);
  expect(colorsOf([PALE])).toEqual([['--grid', '--sold']]);
  expect(colorsOf(['grid', PALE])).toEqual([['--sold', '--sold']]);
  expect(colorsOf(['sold'])).toEqual([
    ['--grid', '--grid'],
    ['--grid', '--grid'],
  ]);

  const bars = {
    ...COMPARED,
    series: [
      { color: '--sold', side: 'up' },
      { color: '--grid', side: 'down' },
      { color: '--sold', side: 'up', isPale: true },
      { color: '--grid', side: 'down', isPale: true },
    ] as const,
  };
  expect(visibleIn(bars, ['sold']).has).toEqual([false, true, false, true]);
  expect(visibleIn(bars, ['sold', PALE]).series).toEqual([bars.series[1]]);
  expect(visibleIn(bars, ['sold', 'grid']).has).toEqual([false, false, true, true]);
});
