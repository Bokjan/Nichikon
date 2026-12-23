import { vi } from 'vitest';
import type { EnergyItem, Power, Reading, Site } from '../api/client';
import { addDays } from '../format';
import { STATE } from './eventSource';

type Answer = () => Response | Promise<Response>;

export const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  });

export const failure = (status: number, code: string, headers: Record<string, string> = {}) =>
  json({ code }, status, headers);

export const HOME: Site = { id: 1, name: '自宅', role: 'owner', timezone: 'Asia/Tokyo' };
export const PARENTS: Site = { id: 2, name: '実家', role: 'viewer', timezone: 'Asia/Tokyo' };

const HOUR_MS = 3_600_000;
/** The homes above are in Japan, 9 hours ahead of UTC. */
const JAPAN = 9;
const midnight = (date: string, offset: number) =>
  Date.parse(`${date}T00:00:00Z`) - offset * HOUR_MS;

/** What was measured on a day, one value a minute from its start. Empty if nothing is given. */
export function powerOf(date: string, change: Partial<Power> = {}, offset = JAPAN): Power {
  return {
    start: new Date(midnight(date, offset)).toISOString(),
    end: new Date(midnight(addDays(date, 1), offset)).toISOString(),
    step_s: 60,
    pv_power_w: [],
    house_power_w: [],
    grid_power_w: [],
    battery_power_w: [],
    soc_percent: [],
    ...change,
  };
}

export function energyOf(
  date: string,
  change: Partial<EnergyItem> = {},
  offset = JAPAN,
): EnergyItem {
  const { start, end } = powerOf(date, {}, offset);
  return {
    start,
    end,
    pv_wh: null,
    house_wh: null,
    bought_wh: null,
    sold_wh: null,
    charged_wh: null,
    discharged_wh: null,
    gap_from: null,
    has_data: false,
    implausible: 0,
    restrained: 0,
    faulty: 0,
    fault_code: null,
    resets: 0,
    samples: 0,
    soc_last: null,
    ...change,
  };
}

/** Stands in for the server at the level of `fetch`: with users, their homes and one cookie. */
export class FakeServer {
  users: Record<string, { password: string; sites: Site[] }> = {
    alice: { password: 'secret', sites: [HOME, PARENTS] },
    bob: { password: 'hidden', sites: [{ ...HOME, id: 3, name: '別荘' }] },
  };
  /** Who is logged in according to the cookie. */
  user: string | null = null;
  reading: Reading | null = null;
  /** What was measured on each day. */
  power: Partial<Power> = {};
  energy: Partial<EnergyItem> = {};
  /** Its clock, if that is not the one of the browser. */
  now: (() => number) | null = null;
  /** Hours by which the homes are ahead of UTC. */
  offset = JAPAN;
  /** Answers to give instead, by method and path. */
  readonly overrides = new Map<string, Answer>();
  readonly requests: string[] = [];
  /** The dates for which the curves and the totals have been asked, in order. */
  readonly dates = { power: [] as string[], energy: [] as string[] };
  /** Requests that have been given up by the browser. */
  readonly aborted: string[] = [];

  constructor() {
    vi.stubGlobal('fetch', (request: Request, init: RequestInit) => this.#fetch(request, init));
  }

  count(request: string): number {
    return this.requests.filter((other) => other === request).length;
  }

  #fetch(request: Request, { signal }: RequestInit): Promise<Response> {
    const name = `${request.method} ${new URL(request.url).pathname}`;
    this.requests.push(name);
    return new Promise((resolve, reject) => {
      signal?.addEventListener('abort', () => {
        this.aborted.push(name);
        reject(signal.reason);
      });
      Promise.resolve(this.#answer(name, request))
        .then((response) => {
          response.headers.set('Date', new Date(this.now?.() ?? Date.now()).toUTCString());
          return response;
        })
        .then(resolve, reject);
    });
  }

  async #answer(name: string, request: Request): Promise<Response> {
    const { pathname, searchParams } = new URL(request.url);
    const what = pathname.split('/').at(-1);
    const date = searchParams.get('from') ?? '';
    if (what === 'power' || what === 'energy') this.dates[what].push(date);
    const override = this.overrides.get(name);
    if (override) return override();
    if (name === 'POST /api/v1/auth/login') {
      const { username, password } = await request.json();
      if (this.users[username]?.password !== password) return failure(401, 'invalid_credentials');
      this.user = username;
      return json({ username, is_admin: false });
    }
    if (name === 'POST /api/v1/auth/logout') {
      this.user = null;
      return new Response(null, { status: 204 });
    }
    const user = this.user === null ? undefined : this.users[this.user];
    if (!user) return failure(401, 'unauthenticated');
    if (name === 'GET /api/v1/account') return json({ username: this.user, is_admin: false });
    if (name === 'GET /api/v1/sites') return json({ sites: user.sites });
    const id = /^GET \/api\/v1\/sites\/(\d+)\/\w+$/.exec(name)?.[1];
    const site = user.sites.find((site) => String(site.id) === id);
    if (!site) return failure(404, 'not_found');
    if (what === 'power') return json(powerOf(date, this.power, this.offset));
    if (what === 'energy') {
      const item = energyOf(date, this.energy, this.offset);
      const hasBegun = Date.parse(item.start) <= (this.now?.() ?? Date.now());
      return json({ items: hasBegun ? [item] : [] });
    }
    return json({ site, ...STATE, reading: this.reading });
  }
}

/** An answer that comes when the test wants it to. */
export function later() {
  let answer: (response: Response) => void = () => {};
  const response = new Promise<Response>((resolve) => {
    answer = resolve;
  });
  return { answer, wait: () => response };
}
