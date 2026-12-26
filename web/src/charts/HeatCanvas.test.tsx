import { act, render } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';
import { followAppearance } from '../appearance';
import HeatCanvas from './HeatCanvas';
import { useShades } from './shades';

/** What was filled: the colour, and the column and row at which it begins. */
let filled: [string, number, number][];
let isDark: boolean;
let isPaper: boolean;
const changes = new Set<() => void>();

beforeEach(() => {
  filled = [];
  isDark = false;
  isPaper = false;
  changes.clear();
  vi.stubGlobal('matchMedia', (query: string) => ({
    get matches() {
      return query === 'print' ? isPaper : isDark && query.includes('dark');
    },
    addEventListener: (_: string, tell: () => void) => void changes.add(tell),
    removeEventListener: (_: string, tell: () => void) => void changes.delete(tell),
  }));
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  // Three columns and two rows of 100 pixels each.
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
    ...{ width: 300, height: 200 },
  } as DOMRect);
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(contextOf as never);
});

/** As much of a canvas as is used. */
function contextOf(this: HTMLCanvasElement) {
  return {
    ...{ canvas: this, fillStyle: '', moveTo() {}, lineTo() {}, stroke() {} },
    createPattern: () => 'hatching',
    fillRect(x: number, y: number) {
      filled.push([this.fillStyle, x / 100, y / 100]);
    },
  };
}

const CELLS = Int8Array.from([0, 1, -1, -2, 1, 0]);

it('fills column by column from the top down', () => {
  document.documentElement.style.setProperty('--unknown', 'grey');
  render(<HeatCanvas cells={CELLS} rows={2} shades={['pale', 'deep']} hatched={-1} />);
  expect(filled).toEqual([
    ['pale', 0, 0],
    ['pale', 2, 1],
    ['deep', 0, 1],
    ['deep', 2, 0],
    // Hatched on a grey of its own. The other one that is below 0 stays empty.
    ['grey', 1, 0],
    ['hatching', 1, 0],
  ]);
});

function Shaded() {
  return <HeatCanvas cells={CELLS} rows={2} shades={useShades('house')} hatched={-1} />;
}

it('is painted again with other colours when it gets dark, and for paper', () => {
  const root = document.documentElement.style;
  root.setProperty('--house-shades', 'pale deep');
  const stop = followAppearance();
  render(<Shaded />);
  const count = filled.length;
  root.setProperty('--house-shades', 'black white');
  isDark = true;
  act(() => changes.forEach((tell) => void tell()));
  expect(filled.slice(count).map(([color]) => color)).toContain('white');
  expect(filled.slice(count).map(([color]) => color)).not.toContain('deep');
  // The style sheet has the light ones for it.
  root.setProperty('--house-shades', 'pale deep');
  isPaper = true;
  filled = [];
  act(() => changes.forEach((tell) => void tell()));
  expect(filled.map(([color]) => color)).toContain('deep');
  stop();
});
