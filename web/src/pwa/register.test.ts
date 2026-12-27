import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { findWorker, registerWorker } from './register';

class FakeWorker extends EventTarget {
  state: ServiceWorkerState;

  constructor(state: ServiceWorkerState) {
    super();
    this.state = state;
  }

  become(state: ServiceWorkerState) {
    this.state = state;
    this.dispatchEvent(new Event('statechange'));
  }
}

interface FakeRegistration {
  installing: FakeWorker | null;
  waiting: FakeWorker | null;
  active: FakeWorker | null;
  update: () => Promise<void>;
}

let registration: FakeRegistration | undefined;
const register = vi.fn(async () => registration);

beforeEach(() => {
  registration = { installing: null, waiting: null, active: null, update: async () => {} };
  vi.stubGlobal('isSecureContext', true);
  const value = { register, getRegistration: async () => registration };
  Object.defineProperty(navigator, 'serviceWorker', { value, configurable: true });
});

afterEach(() => void Reflect.deleteProperty(navigator, 'serviceWorker'));

const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

/** What it says, or that it is still waiting. */
async function find() {
  const search = { found: 'waiting' as unknown };
  void findWorker().then((found) => (search.found = found));
  await settle();
  return search;
}

it('waits for the first worker of this browser', async () => {
  const worker = new FakeWorker('installing');
  Object.assign(registration ?? {}, { installing: worker });
  registerWorker(true);
  const search = await find();
  expect(search.found).toBe('waiting');
  Object.assign(registration ?? {}, { installing: null, active: worker });
  worker.become('activated');
  await settle();
  expect(search.found).toBe(registration);
});

it('finds none if the server has it removed, which takes a moment', async () => {
  const removing = new FakeWorker('installing');
  Object.assign(registration ?? {}, {
    installing: removing,
    active: new FakeWorker('activated'),
  });
  registerWorker(true);
  const search = await find();
  expect(search.found).toBe('waiting');
  registration = undefined;
  removing.become('activated');
  await settle();
  expect(search.found).toBeNull();
});

it('keeps the old one if the new one cannot be installed, and finds none if there is no old one', async () => {
  const active = new FakeWorker('activated');
  for (const old of [active, null]) {
    const worker = new FakeWorker('installing');
    Object.assign(registration ?? {}, { installing: worker, active: old });
    const search = await find();
    Object.assign(registration ?? {}, { installing: null });
    worker.become('redundant');
    await settle();
    expect(search.found).toBe(old && registration);
  }
});

it('does not wait for ever for a browser that does not say whether there is a newer one', async () => {
  const active = new FakeWorker('activated');
  Object.assign(registration ?? {}, { active, update: () => new Promise(() => {}) });
  vi.useFakeTimers();
  registerWorker(true);
  const search = { found: 'waiting' as unknown };
  void findWorker().then((found) => (search.found = found));
  await vi.advanceTimersByTimeAsync(14_000);
  expect(search.found).toBe('waiting');
  await vi.advanceTimersByTimeAsync(1000);
  vi.useRealTimers();
  expect(search.found).toBe(registration);
});

it('finds none where there is none, or where it is forbidden', async () => {
  registration = undefined;
  expect((await find()).found).toBeNull();
  register.mockRejectedValueOnce(new Error('forbidden'));
  registerWorker(true);
  expect((await find()).found).toBeNull();
  Reflect.deleteProperty(navigator, 'serviceWorker');
  expect((await find()).found).toBeNull();
});
