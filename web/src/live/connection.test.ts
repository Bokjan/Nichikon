import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Current } from '../api/client';
import { FakeEventSource, reading, STATE } from '../test/eventSource';
import { setVisibility } from '../test/page';
import { ageOf, LiveConnection, type Reason, SETTLE_MS } from './connection';

const URL = '/api/v1/sites/1/live';
const MINUTE = 60_000;

const ask = vi.fn<() => Promise<Reason>>();
let connection: LiveConnection;

beforeEach(() => {
  vi.useFakeTimers();
  // The longest of the possible delays.
  vi.spyOn(Math, 'random').mockReturnValue(1);
  ask.mockReset().mockResolvedValue({ kind: 'unavailable' });
  connection = new LiveConnection({ url: URL, ask });
});

afterEach(() => {
  connection.stop();
  expect(vi.getTimerCount(), 'timers that are left').toBe(0);
});

const snapshot = () => connection.getSnapshot();
const opened = () => FakeEventSource.all.length;
const wait = (time: number) => vi.advanceTimersByTimeAsync(time);

/** Lets time pass in which the server sends what it always sends. */
async function waitWithPings(time: number) {
  for (let passed = 0; passed < time; passed += 15_000) {
    await wait(15_000);
    FakeEventSource.last.send('ping');
  }
}

function connect() {
  connection.start();
  FakeEventSource.last.send('state', STATE);
}

/** The device sleeps: the time of day goes on, but timers and `performance.now()` do not. */
function sleep(time: number) {
  vi.setSystemTime(Date.now() + time);
}

const current = (change = {}): Current => ({
  site: { id: 1, name: '自宅', role: 'owner', shared_by: null, timezone: 'Asia/Tokyo' },
  ...STATE,
  reading: reading(change),
});

describe('while somebody is looking', () => {
  it('passes on what the server sends', () => {
    expect(snapshot().status).toBe('paused');
    connection.start();
    expect(FakeEventSource.last.url).toBe(URL);
    expect(snapshot()).toEqual({
      status: 'connecting',
      reading: null,
      state: null,
      isLost: false,
      isSettled: false,
    });

    FakeEventSource.last.send('state', STATE);
    expect(snapshot()).toMatchObject({ status: 'connected', state: STATE, reading: null });
    FakeEventSource.last.send('reading', reading({ pv_power_w: 1 }));
    FakeEventSource.last.send('reading', reading({ pv_power_w: 2 }));
    expect(snapshot().reading?.value.pv_power_w).toBe(2);
  });

  it('says when everything that belongs to the state should have arrived', async () => {
    const settled = () => snapshot().isSettled;
    connection.start();
    await wait(5000);
    FakeEventSource.last.send('state', STATE);
    await wait(SETTLE_MS - 100);
    expect(settled()).toBe(false);
    await wait(100);
    expect(settled()).toBe(true);
    // The same again, after the regular end of a connection.
    FakeEventSource.last.send('state', STATE);
    expect(settled()).toBe(true);

    setVisibility('hidden');
    expect(settled()).toBe(false);
    setVisibility('visible');
    await wait(5000);
    expect(snapshot()).toMatchObject({ state: STATE, isSettled: false });
    FakeEventSource.last.send('state', STATE);
    await wait(SETTLE_MS);
    expect(settled()).toBe(true);
  });

  it.each([
    { connection: 'offline' },
    { connection: 'connecting' },
    { device: 'not_found' },
  ] as const)('waits again when something has come back: %o', async (change) => {
    connect();
    FakeEventSource.last.send('state', {
      ...STATE,
      collector: { ...STATE.collector, ...change },
    });
    await wait(SETTLE_MS);
    expect(snapshot().isSettled).toBe(true);
    const seen: boolean[] = [];
    connection.subscribe(() => seen.push(snapshot().isSettled));
    FakeEventSource.last.send('state', STATE);
    // Not even for a moment, since the screen could show it.
    expect(seen).toEqual([false]);
    await wait(SETTLE_MS);
    expect(snapshot().isSettled).toBe(true);
  });

  it('waits again when the server has come back', async () => {
    connect();
    await wait(SETTLE_MS);
    FakeEventSource.last.break();
    while (!snapshot().isLost) {
      await wait(1000);
      FakeEventSource.last.break();
    }
    expect(snapshot().isSettled).toBe(false);
    while (FakeEventSource.open.length === 0) await wait(1000);
    FakeEventSource.last.send('state', STATE);
    expect(snapshot()).toMatchObject({ isLost: false, isSettled: false });
    await wait(SETTLE_MS);
    expect(snapshot().isSettled).toBe(true);
  });

  it('tells its listeners only of changes', () => {
    connect();
    const listener = vi.fn();
    const unsubscribe = connection.subscribe(listener);
    FakeEventSource.last.send('ping');
    expect(listener).not.toHaveBeenCalled();
    FakeEventSource.last.send('reading', reading());
    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();
    FakeEventSource.last.send('reading', reading());
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it('opens one connection, however often it is started', () => {
    connection.start();
    connection.start();
    expect(opened()).toBe(1);
  });

  it('can be started again', () => {
    connect();
    connection.stop();
    expect(FakeEventSource.open).toHaveLength(0);
    expect(snapshot().status).toBe('paused');
    connection.start();
    expect(FakeEventSource.open).toHaveLength(1);
  });
});

describe('when nobody is looking', () => {
  const ways: [string, () => void, () => void][] = [
    ['hidden', () => setVisibility('hidden'), () => setVisibility('visible')],
    [
      'left, and restored from the back-forward cache',
      () => window.dispatchEvent(new Event('pagehide')),
      () => window.dispatchEvent(new Event('pageshow')),
    ],
    [
      'frozen',
      () => document.dispatchEvent(new Event('freeze')),
      () => document.dispatchEvent(new Event('resume')),
    ],
  ];

  it.each(ways)('closes at once and opens again on return: %s', async (_, leave, comeBack) => {
    connect();
    FakeEventSource.last.send('reading', reading({ age_s: 1 }));
    leave();
    expect(FakeEventSource.open).toHaveLength(0);
    expect(snapshot().status).toBe('paused');
    await wait(10 * MINUTE);
    expect(opened()).toBe(1);
    expect(snapshot().isLost).toBe(false);

    comeBack();
    expect(opened()).toBe(2);
    expect(FakeEventSource.open).toHaveLength(1);
    expect(snapshot()).toMatchObject({ status: 'connecting', isLost: false });
    // The old value is still there, but not as if it were new.
    const { reading: old } = snapshot();
    expect(old && ageOf(old)).toBe(601);
  });

  it('also returns if the browser only says that the page is visible', () => {
    connect();
    window.dispatchEvent(new Event('pagehide'));
    expect(FakeEventSource.open).toHaveLength(0);
    setVisibility('visible');
    expect(FakeEventSource.open).toHaveLength(1);
  });

  it('does not open before a page that was loaded in the background is shown', () => {
    setVisibility('hidden');
    connection.start();
    expect(opened()).toBe(0);
    setVisibility('visible');
    expect(opened()).toBe(1);
  });

  it('forgets the next attempt and what it was asking', async () => {
    connection.start();
    FakeEventSource.last.break();
    setVisibility('hidden');
    await wait(MINUTE);
    expect(opened()).toBe(1);

    setVisibility('visible');
    let answer: (reason: Reason) => void = () => {};
    ask.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );
    FakeEventSource.last.refuse();
    setVisibility('hidden');
    answer({ kind: 'not_found' });
    await wait(MINUTE);
    expect(opened()).toBe(2);
    expect(snapshot().status).toBe('paused');
  });

  it('begins with short delays again on return', async () => {
    connection.start();
    for (let i = 0; i < 6; i++) {
      FakeEventSource.last.break();
      await wait(30_000);
    }
    setVisibility('hidden');
    setVisibility('visible');
    const before = opened();
    FakeEventSource.last.break();
    await wait(2000);
    expect(opened()).toBe(before + 1);
  });

  it('does nothing after it has been stopped', () => {
    connect();
    connection.stop();
    setVisibility('hidden');
    setVisibility('visible');
    window.dispatchEvent(new Event('online'));
    window.dispatchEvent(new Event('pageshow'));
    expect(opened()).toBe(1);
  });
});

describe('when the connection ends', () => {
  it('replaces it after the regular end without a visible effect', async () => {
    connect();
    FakeEventSource.last.send('reading', reading());
    await waitWithPings(5 * MINUTE);
    const listener = vi.fn();
    connection.subscribe(listener);

    FakeEventSource.last.break();
    // Not left to the browser, which would open a second one.
    expect(FakeEventSource.open).toHaveLength(0);
    await wait(1000);
    expect(opened()).toBe(2);
    FakeEventSource.last.send('ping');
    await wait(9000);
    expect(listener).not.toHaveBeenCalled();
    expect(snapshot().status).toBe('connected');
  });

  it('waits longer after each failure, but never more than half a minute', async () => {
    connection.start();
    for (const delay of [2000, 4000, 8000, 16_000, 30_000, 30_000]) {
      const before = opened();
      FakeEventSource.last.break();
      await wait(delay - 1);
      expect(opened(), `before ${delay}`).toBe(before);
      await wait(1);
      expect(opened(), `after ${delay}`).toBe(before + 1);
    }
  });

  it('also waits longer if each connection ends as soon as it has begun', async () => {
    connection.start();
    for (const delay of [2000, 4000, 8000, 8000]) {
      const before = opened();
      FakeEventSource.last.send('state', STATE);
      FakeEventSource.last.break();
      await wait(delay - 1);
      expect(opened()).toBe(before);
      await wait(1);
    }
  });

  it('does not wait long for a server that has just come back', async () => {
    connection.start();
    for (let i = 0; i < 6; i++) {
      FakeEventSource.last.break();
      await wait(30_000);
    }
    FakeEventSource.last.send('state', STATE);
    const before = opened();
    FakeEventSource.last.break();
    await wait(8000);
    expect(opened()).toBe(before + 1);
  });

  it('does not go back to an older reading when the server has been restarted', async () => {
    connect();
    FakeEventSource.last.send('reading', reading({ pv_power_w: 1, age_s: 1 }));
    FakeEventSource.last.break();
    await wait(2000);
    const power = () => snapshot().reading?.value.pv_power_w;
    FakeEventSource.last.send('reading', reading({ pv_power_w: 2, age_s: 40 }));
    expect(power()).toBe(1);
    FakeEventSource.last.send('reading', reading({ pv_power_w: 3, age_s: 0 }));
    expect(power()).toBe(3);
    // From here on, the server is right about the order. A delay on the way says nothing.
    FakeEventSource.last.send('reading', reading({ pv_power_w: 4, age_s: 1 }));
    expect(power()).toBe(4);
  });

  it('says that the server is lost only after 10 seconds', async () => {
    connect();
    await waitWithPings(MINUTE);
    FakeEventSource.last.break();
    await wait(9000);
    expect(snapshot()).toMatchObject({ status: 'connected', isLost: false });
    await wait(2000);
    expect(snapshot()).toMatchObject({ status: 'connecting', isLost: true });

    await wait(30_000);
    FakeEventSource.last.send('state', STATE);
    expect(snapshot()).toMatchObject({ status: 'connected', isLost: false });
  });

  it('counts the 10 seconds from the first failure and not from the last', async () => {
    connection.start();
    for (let second = 0; second < 11; second++) {
      FakeEventSource.last.break();
      await wait(1000);
    }
    expect(snapshot().isLost).toBe(true);
  });

  it('is lost if the first connection never gets an answer', async () => {
    connection.start();
    await wait(11_000);
    expect(snapshot()).toMatchObject({ status: 'connecting', isLost: true });
  });
});

describe('when nothing arrives any more', () => {
  it('takes 35 seconds of silence for a dead connection', async () => {
    connect();
    await wait(34_000);
    expect(opened()).toBe(1);
    await wait(1000);
    expect(FakeEventSource.open).toHaveLength(0);
    await wait(1000);
    expect(FakeEventSource.open).toHaveLength(1);
    expect(snapshot().isLost).toBe(false);
  });

  it.each(['state', 'reading', 'ping'] as const)('counts from the last %s', async (event) => {
    connect();
    await wait(30_000);
    FakeEventSource.last.send(event, event === 'reading' ? reading() : STATE);
    await wait(34_000);
    expect(opened()).toBe(1);
  });

  it('also gives up an attempt that gets no answer', async () => {
    connection.start();
    await wait(35_000);
    expect(FakeEventSource.open).toHaveLength(0);
    await wait(2000);
    expect(opened()).toBe(2);
  });

  it('notices after the device has slept', async () => {
    connect();
    sleep(10 * MINUTE);
    await wait(2000);
    expect(opened()).toBe(2);
    expect(snapshot().isLost).toBe(false);
  });
});

describe('after the device has slept', () => {
  it.each(['state', 'reading', 'ping'] as const)('does not use a %s from before', async (event) => {
    connect();
    FakeEventSource.last.send('reading', reading({ pv_power_w: 1, age_s: 1 }));
    sleep(10 * MINUTE);
    const old = { ...STATE, collector: { ...STATE.collector, connection: 'offline' } };
    // It was waiting in the browser, and comes before any timer.
    FakeEventSource.last.send(event, event === 'reading' ? reading({ pv_power_w: 2 }) : old);
    expect(snapshot().state).toEqual(STATE);
    const { reading: known } = snapshot();
    expect(known?.value.pv_power_w).toBe(1);
    expect(known && ageOf(known)).toBe(601);
    expect(FakeEventSource.open).toHaveLength(0);
    await wait(1000);
    expect(FakeEventSource.open).toHaveLength(1);
  });

  it('does not wait for the rest of a long delay', async () => {
    connection.start();
    for (let i = 0; i < 6; i++) {
      FakeEventSource.last.break();
      await wait(30_000);
    }
    FakeEventSource.last.break();
    const before = opened();
    sleep(MINUTE);
    await wait(1000);
    expect(opened()).toBe(before + 1);
  });
});

describe('when the server refuses', () => {
  it('stops for good if there is no such site', async () => {
    connect();
    ask.mockResolvedValue({ kind: 'not_found' });
    FakeEventSource.last.refuse();
    await wait(MINUTE);
    expect(snapshot()).toMatchObject({ status: 'not_found', isLost: false });
    setVisibility('hidden');
    setVisibility('visible');
    window.dispatchEvent(new Event('online'));
    await wait(MINUTE);
    expect(opened()).toBe(1);
    expect(snapshot().status).toBe('not_found');
  });

  it('stops if nobody is logged in', async () => {
    connect();
    ask.mockResolvedValue({ kind: 'unauthenticated' });
    FakeEventSource.last.refuse();
    await wait(MINUTE);
    expect(opened()).toBe(1);
    expect(snapshot().status).toBe('paused');
  });

  it('tries again later if the server is busy', async () => {
    connection.start();
    FakeEventSource.last.refuse();
    await wait(2000);
    expect(opened()).toBe(2);
    FakeEventSource.last.refuse();
    await wait(3999);
    expect(opened()).toBe(2);
    await wait(1);
    expect(opened()).toBe(3);
    FakeEventSource.last.refuse();
    await wait(6000);
    expect(snapshot().isLost).toBe(true);
    expect(ask).toHaveBeenCalledTimes(3);
  });

  it('shows what an ordinary request says if only the stream is refused', async () => {
    connection.start();
    ask.mockResolvedValue({ kind: 'available', current: current({ pv_power_w: 7 }) });
    for (let i = 0; i < 5; i++) {
      FakeEventSource.last.refuse();
      await wait(30_000);
    }
    // The server is there, so it is not lost, but this is no live connection either.
    expect(snapshot()).toMatchObject({
      status: 'connecting',
      isLost: false,
      state: STATE,
      isSettled: true,
    });
    expect(snapshot().reading?.value.pv_power_w).toBe(7);
  });

  it('compares with the present age of the known reading', async () => {
    connect();
    FakeEventSource.last.send('reading', reading({ pv_power_w: 1, age_s: 1 }));
    await waitWithPings(MINUTE);
    // Older than the known one was when it arrived, but newer than it is now.
    ask.mockResolvedValue({ kind: 'available', current: current({ pv_power_w: 7, age_s: 50 }) });
    FakeEventSource.last.refuse();
    await wait(500);
    expect(snapshot().reading?.value.pv_power_w).toBe(7);
  });

  it('does not replace a reading with an older one', async () => {
    connect();
    FakeEventSource.last.send('reading', reading({ pv_power_w: 1, age_s: 1 }));
    ask.mockResolvedValue({ kind: 'available', current: current({ pv_power_w: 7, age_s: 50 }) });
    FakeEventSource.last.refuse();
    await wait(1000);
    expect(snapshot().reading?.value.pv_power_w).toBe(1);
  });
});

describe('what the browser says about the network', () => {
  const say = (event: 'online' | 'offline') => window.dispatchEvent(new Event(event));

  it('tries at once when it comes back', async () => {
    connection.start();
    for (let i = 0; i < 6; i++) {
      FakeEventSource.last.break();
      await wait(30_000);
    }
    FakeEventSource.last.break();
    await wait(1000);
    const before = opened();
    say('online');
    expect(opened()).toBe(before + 1);
    expect(FakeEventSource.open).toHaveLength(1);
    // The failures from before say nothing about the network of now.
    FakeEventSource.last.break();
    await wait(2000);
    expect(opened()).toBe(before + 2);
  });

  it('replaces a connection that has been silent since it was offline', async () => {
    connect();
    await wait(1000);
    say('offline');
    say('online');
    expect(opened()).toBe(2);
    expect(FakeEventSource.open).toHaveLength(1);
    // And if that gets no answer, the server is lost from then on.
    await wait(9000);
    expect(snapshot().isLost).toBe(false);
    await wait(2000);
    expect(snapshot().isLost).toBe(true);
  });

  it('makes one attempt a second, however often it comes back', async () => {
    connection.start();
    for (let i = 0; i < 40; i++) {
      say('offline');
      say('online');
      await wait(100);
    }
    expect(opened()).toBeGreaterThanOrEqual(4);
    expect(opened()).toBeLessThanOrEqual(5);
    expect(FakeEventSource.open).toHaveLength(1);
    // The one that is planned is not needed any more once this one works.
    say('online');
    FakeEventSource.last.send('state', STATE);
    const before = opened();
    await wait(5000);
    expect(opened()).toBe(before);
  });

  it('does not close a connection that still works', () => {
    connect();
    say('offline');
    expect(FakeEventSource.open).toHaveLength(1);
    FakeEventSource.last.send('ping');
    say('online');
    expect(opened()).toBe(1);
  });

  it('keeps trying while it is offline', async () => {
    connection.start();
    say('offline');
    FakeEventSource.last.break();
    await wait(2000);
    expect(opened()).toBe(2);
  });

  it('does not connect a hidden page', () => {
    connect();
    setVisibility('hidden');
    say('offline');
    say('online');
    expect(opened()).toBe(1);
  });
});

describe('the age of a reading', () => {
  const age = () => {
    const { reading } = snapshot();
    return reading && ageOf(reading);
  };

  it('is what the server says and the time since then', async () => {
    connect();
    FakeEventSource.last.send('reading', reading({ age_s: 40 }));
    expect(age()).toBe(40);
    await wait(5000);
    expect(age()).toBe(45);
  });

  it('includes the time that the device has slept', () => {
    connect();
    FakeEventSource.last.send('reading', reading({ age_s: 1 }));
    sleep(5 * MINUTE);
    expect(age()).toBe(301);
  });

  it('does not become less when the time of day is set back', async () => {
    connect();
    FakeEventSource.last.send('reading', reading({ age_s: 1 }));
    await wait(5000);
    sleep(-60 * MINUTE);
    expect(age()).toBe(6);
  });
});
