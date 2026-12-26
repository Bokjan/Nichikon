import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import page from '../index.html?raw';
import {
  chooseAppearance,
  followAppearance,
  isDark,
  useAppearance,
  watchScheme,
} from './appearance';
import early from './early.js?raw';
import tokens from './styles/tokens.css?raw';

const KEY = 'nichikon.appearance';

let isSystemDark: boolean;
let listeners: Set<() => void>;
let stop = () => {};

beforeEach(() => {
  isSystemDark = false;
  listeners = new Set();
  vi.stubGlobal('matchMedia', (query: string) => ({
    get matches() {
      return query === '(prefers-color-scheme: dark)' && isSystemDark;
    },
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
  }));
  delete document.documentElement.dataset.scheme;
  document.head.innerHTML = /<meta name="theme-color"[^>]*>/.exec(page)?.[0] ?? '';
});

afterEach(() => {
  stop();
  stop = () => {};
  chooseAppearance('system');
  document.head.innerHTML = '';
  delete document.documentElement.dataset.scheme;
});

const follow = () => {
  stop = followAppearance();
};
const bars = () => document.querySelector('meta')?.content;
const state = () => [document.documentElement.dataset.scheme, bars()];
function turn(dark: boolean) {
  isSystemDark = dark;
  for (const listener of [...listeners]) listener();
}

describe('light and dark', () => {
  it('are those of the system, also when it changes', () => {
    follow();
    expect(isDark()).toBe(false);
    turn(true);
    expect(isDark()).toBe(true);
  });

  it('stay as they were chosen, whatever the system does', () => {
    follow();
    chooseAppearance('dark');
    expect(isDark()).toBe(true);
    turn(true);
    chooseAppearance('light');
    expect(isDark()).toBe(false);
    chooseAppearance('system');
    expect(isDark()).toBe(true);
  });

  it('follow another tab, and what is not known is that of the system', () => {
    const { result } = renderHook(useAppearance);
    follow();
    for (const [value, dark] of [
      ['dark', true],
      ['sepia', false],
    ] as const) {
      localStorage.setItem(KEY, value);
      act(() => void window.dispatchEvent(new StorageEvent('storage', { key: KEY })));
      expect(isDark()).toBe(dark);
    }
    expect(result.current).toBe('system');
  });

  it('tell those who paint for themselves, but only of a change', () => {
    follow();
    const painted = vi.fn(() => isDark());
    const unwatch = watchScheme(painted);
    chooseAppearance('light');
    expect(painted).not.toHaveBeenCalled();
    chooseAppearance('dark');
    expect(painted).toHaveReturnedWith(true);
    unwatch();
    chooseAppearance('light');
    expect(painted).toHaveBeenCalledTimes(1);
  });

  it('are the same before the first paint as afterwards', () => {
    for (const dark of [false, true]) {
      for (const value of [null, 'system', 'light', 'dark', 'sepia']) {
        isSystemDark = dark;
        if (value === null) localStorage.removeItem(KEY);
        else localStorage.setItem(KEY, value);
        new Function(early)();
        const before = state();
        delete document.documentElement.dataset.scheme;
        follow();
        expect(state(), `${value}, system ${dark}`).toEqual(before);
        stop();
      }
    }
  });

  it('give the bars of a phone the colour of the page', () => {
    const [light, dark] = [...tokens.matchAll(/--canvas: (#\w+);/g)].map(([, color]) => color);
    expect(bars()).toBe(light);
    follow();
    chooseAppearance('dark');
    expect(bars()).toBe(dark);
    chooseAppearance('light');
    expect(bars()).toBe(light);
  });
});
