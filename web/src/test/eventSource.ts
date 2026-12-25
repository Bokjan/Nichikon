import type { LiveState, Reading } from '../api/client';

/** An `EventSource` whose other end is the test. */
export class FakeEventSource extends EventTarget {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;
  static all: FakeEventSource[] = [];

  readonly url: string;
  readyState: number = FakeEventSource.CONNECTING;

  constructor(url: string) {
    super();
    this.url = url;
    FakeEventSource.all.push(this);
  }

  /** Those that are not closed. There should never be more than one. */
  static get open(): FakeEventSource[] {
    return FakeEventSource.all.filter((source) => source.readyState !== FakeEventSource.CLOSED);
  }

  static get last(): FakeEventSource {
    const last = FakeEventSource.all.at(-1);
    if (!last) throw new Error('no connection has been opened');
    return last;
  }

  close(): void {
    this.readyState = FakeEventSource.CLOSED;
  }

  /** Something arrives. A real one says nothing any more after it has been closed. */
  send(event: 'state' | 'reading' | 'ping', data: unknown = {}): void {
    if (this.readyState === FakeEventSource.CLOSED) return;
    this.readyState = FakeEventSource.OPEN;
    this.dispatchEvent(new MessageEvent(event, { data: JSON.stringify(data) }));
  }

  /** The connection ends or cannot be made. A real one would now try again by itself. */
  break(): void {
    if (this.readyState === FakeEventSource.CLOSED) return;
    this.readyState = FakeEventSource.CONNECTING;
    this.dispatchEvent(new Event('error'));
  }

  /** The server answers with an error. */
  refuse(): void {
    if (this.readyState === FakeEventSource.CLOSED) return;
    this.readyState = FakeEventSource.CLOSED;
    this.dispatchEvent(new Event('error'));
  }
}

export const STATE: LiveState = {
  collector: { connection: 'online', device: 'found', last_seen_at: '2026-12-24T03:00:00Z' },
  estimate: null,
  health_percent: 100,
  grid: 'connected',
};

export function reading(change: Partial<Reading> = {}): Reading {
  return {
    ts: '2026-12-24T03:00:00Z',
    age_s: 1,
    pv_power_w: 3210,
    house_power_w: 1234,
    grid_power_w: -500,
    battery_power_w: 2476,
    soc_percent: 56,
    fault: false,
    operating_state: 'charging',
    operation_mode: 'green',
    schedule: null,
    output_restrained: false,
    chargeable_wh: 5000,
    dischargeable_wh: 6000,
    discharge_capacity_wh: 13_034,
    ...change,
  };
}
