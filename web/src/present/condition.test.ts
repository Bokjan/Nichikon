import { describe, expect, it } from 'vitest';
import type { LiveState } from '../api/client';
import type { LiveSnapshot } from '../live/connection';
import { reading, STATE } from '../test/eventSource';
import { judge, noticeText } from './condition';

const FINE: LiveSnapshot = {
  status: 'connected',
  reading: { value: reading(), receivedAt: { monotonic: 0, wall: 0 } },
  state: STATE,
  isLost: false,
  isSettled: true,
};

const withCollector = (
  change: Partial<LiveState['collector']>,
  rest: Partial<LiveSnapshot> = {},
) => ({
  ...FINE,
  state: { ...STATE, collector: { ...STATE.collector, ...change } },
  ...rest,
});

describe('with values', () => {
  it('says nothing if all is well', () => {
    expect(judge(FINE, false)).toEqual({ notice: null, isStale: false });
    // The readings tell, and one of them is there.
    expect(judge(withCollector({ device: 'unknown' }), false).notice).toBeNull();
  });

  it('names the cause', () => {
    const cases = [
      [{ ...FINE, isLost: true }, false, 'server'],
      [withCollector({ connection: 'offline' }), false, 'collector'],
      [withCollector({ device: 'not_found' }), false, 'device'],
      [withCollector({ device: 'other_device_found' }), false, 'other_device'],
      [withCollector({ device: 'several_devices_found' }), false, 'several_devices'],
      [FINE, true, 'old'],
    ] as const;
    for (const [live, isOld, notice] of cases) {
      expect(judge(live, isOld)).toEqual({ notice, isStale: true });
    }
  });

  it('names only the cause that is closest to the user', () => {
    const device = withCollector({ device: 'not_found' });
    expect(judge(device, true).notice).toBe('device');
    const collector = withCollector({ connection: 'offline', device: 'not_found' });
    expect(judge(collector, true).notice).toBe('collector');
    expect(judge({ ...collector, isLost: true }, true).notice).toBe('server');
  });

  it('is not alarmed by old values while newer ones can still be on their way', () => {
    const returned = { ...FINE, isSettled: false };
    expect(judge(returned, true)).toEqual({ notice: null, isStale: true });
    expect(judge(returned, false)).toEqual({ notice: null, isStale: false });
    // What is known does not need any values.
    expect(judge(withCollector({ connection: 'offline' }, { isSettled: false }), true).notice).toBe(
      'collector',
    );
  });
});

describe('while the collector is expected back', () => {
  const connecting = withCollector({ connection: 'connecting' });

  it('gives no alarm, and the values become old as always', () => {
    expect(judge(connecting, false)).toEqual({ notice: null, isStale: false });
    expect(judge(connecting, true)).toEqual({ notice: null, isStale: true });
    expect(judge({ ...connecting, reading: null }, false)).toEqual({
      notice: null,
      isStale: false,
    });
  });

  it('does not repeat what the collector has said about the device', () => {
    const device = withCollector({ connection: 'connecting', device: 'not_found' });
    expect(judge(device, false).notice).toBeNull();
  });

  it('still says that the server is missing', () => {
    expect(judge({ ...connecting, isLost: true }, false).notice).toBe('server');
  });
});

describe('without values', () => {
  const nothing = { reading: null };

  it('says why', () => {
    const cases = [
      [{ ...FINE, ...nothing, state: null, isLost: true }, 'server'],
      [withCollector({ connection: 'offline', last_seen_at: null }, nothing), 'no_collector'],
      [withCollector({ connection: 'offline' }, nothing), 'collector'],
      [withCollector({ device: 'not_found' }, nothing), 'device'],
      [withCollector({ device: 'unknown' }, nothing), 'no_reading'],
      [withCollector({}, nothing), 'no_reading'],
    ] as const;
    for (const [live, notice] of cases) {
      expect(judge(live, false)).toEqual({ notice, isStale: false });
    }
  });

  it('says nothing as long as the server has not answered', () => {
    expect(judge({ ...FINE, ...nothing, state: null }, false).notice).toBeNull();
    // Nor if only the reading is still missing.
    expect(judge({ ...FINE, ...nothing, isSettled: false }, false).notice).toBeNull();
  });
});

it('tells the owner and the others what they can do', () => {
  const { title } = noticeText('collector', 'viewer');
  expect(title).toBe('コレクターと通信できません');
  for (const notice of ['no_collector', 'other_device', 'several_devices'] as const) {
    expect(noticeText(notice, 'viewer').advice).toContain('所有者');
    expect(noticeText(notice, 'owner').advice).not.toContain('所有者');
  }
});

it('says where the values will appear', () => {
  for (const role of ['owner', 'viewer'] as const) {
    expect(noticeText('no_collector', role).advice).toContain('、ここに発電や蓄電池の様子が');
    const { advice } = noticeText('no_collector', role, '「現在」');
    expect(advice).toContain('、「現在」に発電や蓄電池の様子が');
  }
});
