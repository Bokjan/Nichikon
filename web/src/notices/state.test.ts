import { describe, expect, it } from 'vitest';
import type { LiveState } from '../api/client';
import { now } from '../live/clock';
import type { LiveSnapshot } from '../live/connection';
import { judge } from '../present/condition';
import { noticesOf } from '../present/notices';
import { reading, STATE } from '../test/eventSource';
import { HOME } from '../test/server';
import { calmText, isShown, overNow, toldNow } from './state';
import type { Event } from './useEvents';

type Collector = LiveState['collector'];

const LIVE: LiveSnapshot = {
  status: 'connected',
  reading: { value: reading(), receivedAt: now() },
  state: STATE,
  isLost: false,
  isSettled: true,
};
const withCollector = (change: Partial<Collector>): LiveSnapshot => ({
  ...LIVE,
  state: { ...STATE, collector: { ...STATE.collector, ...change } },
});
const calm = (live: LiveSnapshot, isOld = false) => calmText(live, judge(live, isOld));
const over = (live: LiveSnapshot, isOld = false) => [...overNow(live, judge(live, isOld))].sort();
const told = (live: LiveSnapshot, isOld = false) => [...toldNow(live, judge(live, isOld))];

describe('that there is nothing', () => {
  it('is said while the server, the collector and the device say so', () => {
    expect(calm(LIVE)).toBe('異常はありません。');
  });

  it.each([
    ['a device of which nothing is known', withCollector({ device: 'unknown' }), false],
    // No notice says that yet, because new values can come in a moment.
    ['old values just after the connection', { ...LIVE, isSettled: false }, true],
    ['no values', { ...LIVE, reading: null, isSettled: false }, false],
    ['a collector that is not connected', withCollector({ connection: 'offline' }), false],
  ])('is not said with %s', (_, live, isOld) => {
    expect(calm(live, isOld)).toBe('確認しています…');
  });
});

describe('what is over', () => {
  it('is said of everything while nothing is the case', () => {
    expect(over(LIVE)).toEqual(['collector_offline', 'device_not_found', 'fault', 'islanded']);
  });

  it('is not said of a fault and the grid by old values', () => {
    expect(over(LIVE, true)).toEqual(['collector_offline', 'device_not_found']);
    expect(over({ ...LIVE, isSettled: false }, true)).toEqual([
      'collector_offline',
      'device_not_found',
    ]);
  });

  it('is not said of what the collector does not say', () => {
    expect(over(withCollector({ device: 'unknown' }))).toEqual(['collector_offline']);
    expect(over(withCollector({ connection: 'offline' }))).toEqual([]);
    expect(over({ ...LIVE, status: 'connecting' })).toEqual([]);
    const silent = { ...LIVE, state: { ...STATE, grid: null } };
    const value = reading({ fault: null });
    expect(over({ ...silent, reading: { value, receivedAt: now() } })).toEqual([
      'collector_offline',
      'device_not_found',
    ]);
  });
});

const FAULTY: LiveSnapshot = {
  ...LIVE,
  reading: { value: reading({ fault: true }), receivedAt: now() },
};

it('counts as told what a notice says', () => {
  const texts = (live: LiveSnapshot, isOld: boolean) =>
    noticesOf(HOME, live, judge(live, isOld), 0).filter(({ text }) => text !== null).length;
  /** When each kind is the case. Without a notice for it, one would be nowhere on the screen. */
  const cases: Record<Event['kind'], LiveSnapshot> = {
    fault: FAULTY,
    islanded: { ...LIVE, state: { ...STATE, grid: 'islanded' } },
    collector_offline: withCollector({ connection: 'offline' }),
    device_not_found: withCollector({ device: 'not_found' }),
  };
  for (const [kind, live] of Object.entries(cases)) {
    expect(told(live)).toEqual([kind]);
    expect(texts(live, false), kind).toBe(1);
  }
  expect([told(LIVE), texts(LIVE, false)]).toEqual([[], 0]);
  // Something else is told than what the list has.
  expect(told({ ...LIVE, isLost: true })).toEqual([]);
  expect(told(LIVE, true)).toEqual([]);
  expect(told(withCollector({ connection: 'offline', device: 'not_found' }))).toEqual([
    'collector_offline',
  ]);
});

it('takes for shown what is a row or told, and never what it does not know', () => {
  const event = (ending: Event['ending'], kind = 'fault') =>
    ({ kind, ending }) as Pick<Event, 'kind' | 'ending'> as Event;
  const none = new Set<Event['kind']>();
  const fault = new Set<Event['kind']>(['fault']);
  expect(isShown(event('ended'), none, none)).toBe(true);
  expect(isShown(event('unknown'), none, none)).toBe(true);
  expect(isShown(event('ongoing'), none, none)).toBe(false);
  expect(isShown(event('ongoing'), fault, none)).toBe(true);
  expect(isShown(event('ongoing'), none, fault)).toBe(true);
  expect(isShown(event('ongoing', 'islanded'), fault, fault)).toBe(false);
  expect(isShown(event('ended', 'later'), none, none)).toBe(false);
});
