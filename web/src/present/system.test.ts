import { expect, it } from 'vitest';
import type { LiveState, Reading } from '../api/client';
import type { LiveSnapshot } from '../live/connection';
import { reading, STATE } from '../test/eventSource';
import { systemOf } from './system';

const live = (change: Partial<LiveState> = {}, now: Partial<Reading> = {}): LiveSnapshot => ({
  status: 'connected',
  isLost: false,
  isSettled: true,
  state: { ...STATE, grid: 'connected', health_percent: 98, ...change },
  reading: {
    value: reading({ fault: false, ...now }),
    receivedAt: { monotonic: 0, wall: 0 },
  },
});
const values = (snapshot: LiveSnapshot, isStale = false) =>
  systemOf(snapshot, isStale).map(({ value }) => value);
const collector = (change: Partial<LiveState['collector']>) => ({
  collector: { ...STATE.collector, ...change },
});

it('says of each part how it is', () => {
  expect(systemOf(live(), false)).toEqual([
    { name: 'コレクター', value: '接続中' },
    { name: '蓄電システム', value: '異常なし' },
    { name: '電力会社との接続', value: '接続中' },
    { name: '電池の健康度', value: '98%' },
  ]);
  expect(values(live({ grid: 'islanded' }, { fault: true }))).toEqual([
    ...['接続中', '異常あり', '自立運転中', '98%'],
  ]);
});

it('does not guess what is not known', () => {
  const unknown = live({ grid: null, health_percent: null }, { fault: null });
  expect(values(unknown)).toEqual(['接続中', '－', '－', '－']);
  // The collector still says that it is there, and nothing else is of now.
  expect(values(live(), true)).toEqual(['接続中', '－', '－', '－']);
  expect(values({ ...live(), isLost: true }, true)).toEqual(['－', '－', '－', '－']);
  expect(values({ ...live(), state: null, reading: null })).toEqual(['－', '－', '－', '－']);
});

it('says nothing of the device any more when the rest has run out, shortly before the values are old', () => {
  const gone = live({ grid: null, health_percent: null });
  const words = (snapshot: LiveSnapshot) =>
    systemOf(snapshot, false, true).map(({ value }) => value);
  expect(words(gone)).toEqual(['接続中', '－', '－', '－']);
  expect(words(live())).toEqual(['接続中', '異常なし', '接続中', '98%']);
  // A device that never says the rest is there as long as its readings come.
  expect(values(gone)).toEqual(['接続中', '異常なし', '－', '－']);
});

it.each([
  [{ device: 'not_found' }, '接続中', '応答なし'],
  [{ device: 'other_device_found' }, '接続中', '別の機器を検出'],
  [{ device: 'several_devices_found' }, '接続中', '複数の機器を検出'],
  [{ device: 'unknown' }, '接続中', '－'],
  [{ connection: 'connecting' }, '接続待ち', '－'],
  [{ connection: 'offline' }, '未接続', '－'],
] as const)('says what the collector has found: %o', (change, first, second) => {
  expect(values(live(collector(change)), true).slice(0, 2)).toEqual([first, second]);
});
