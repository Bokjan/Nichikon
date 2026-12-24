import { vi } from 'vitest';
import type {
  Credential,
  EnergyItem,
  Extent,
  Periods,
  Power,
  Reading,
  Site,
  SiteSettings,
  Summary,
} from '../api/client';
import { addDays, addMonths } from '../format';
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

/**
 * What was measured on a day, or up to another one, one value a minute from its start. Empty if nothing
 * is given.
 */
export function powerOf(
  date: string,
  change: Partial<Power> = {},
  offset = JAPAN,
  to = addDays(date, 1),
): Power {
  return {
    start: new Date(midnight(date, offset)).toISOString(),
    end: new Date(midnight(to, offset)).toISOString(),
    step_s: 60,
    pv_power_w: [],
    house_power_w: [],
    // As the server does it if nothing is known of the time within a minute.
    pv_power_max_w: change.pv_power_w ?? [],
    house_power_max_w: change.house_power_w ?? [],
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
  to = addDays(date, 1),
): EnergyItem {
  const { start, end } = powerOf(date, {}, offset, to);
  return {
    start,
    end,
    device_replaced: false,
    pv_wh: null,
    house_wh: null,
    bought_wh: null,
    sold_wh: null,
    charged_wh: null,
    discharged_wh: null,
    gap_from: null,
    energy_until: null,
    has_data: false,
    implausible: 0,
    discharge_capacity_wh: null,
    restrained: 0,
    faulty: 0,
    fault_code: null,
    resets: 0,
    samples: 0,
    soc_last: null,
    ...change,
  };
}

/**
 * Up to when the energy of an item is known if nothing is missing: to its end, or to the last full minute
 * before the answer. `null` if there is no energy.
 */
function knownUntil(item: EnergyItem, now: number): string | null {
  const amounts = [item.pv_wh, item.house_wh, item.bought_wh, item.sold_wh];
  if (amounts.every((amount) => amount === null)) return null;
  const minute = now - (now % 60_000);
  return new Date(Math.min(Date.parse(item.end), minute)).toISOString();
}

export function summaryOf(energy: EnergyItem, change: Partial<Summary> = {}): Summary {
  return {
    energy,
    energy_counted_later: false,
    expected_samples: energy.samples,
    is_partial: false,
    soc_min: null,
    soc_max: null,
    empty_minutes: 0,
    pv_power_max: null,
    house_power_max: null,
    efficiency_percent: null,
    no_efficiency: 'unknown',
    ...change,
  };
}

export const credentialOf = (change: Partial<Credential> = {}): Credential => ({
  id: 1,
  name: 'Raspberry Pi',
  created_at: '2026-12-01T00:00:00Z',
  last_seen_at: null,
  connection: 'offline',
  version: null,
  device: 'unknown',
  ...change,
});

/** Of a home in which nothing has been installed. */
export const settingsOf = (change: Partial<SiteSettings> = {}): SiteSettings => ({
  site: HOME,
  credentials: [],
  device: null,
  had_device: false,
  refused_device: null,
  other_device: null,
  refused_connection: null,
  has_reading: false,
  ...change,
});

/** Stands in for the server at the level of `fetch`: with users, their homes and one cookie. */
export class FakeServer {
  users: Record<string, { password: string; sites: Site[] }> = {
    alice: { password: 'secret', sites: [HOME, PARENTS] },
    bob: { password: 'hidden', sites: [{ ...HOME, id: 3, name: '別荘' }] },
  };
  /** Who is logged in according to the cookie. */
  user: string | null = null;
  /** Sessions of the same user in other browsers. */
  others = 0;
  /** Links for a new password that still work: token and user. */
  readonly links = new Map<string, string>();
  reading: Reading | null = null;
  /** What the owner of a home sees. The home itself is that of the list. */
  settings: Partial<SiteSettings> = {};
  /** What has been sent to change homes, in order. */
  readonly changes: { name: string; body: unknown }[] = [];
  /** What was measured on each day. */
  power: Partial<Power> = {};
  energy: Partial<EnergyItem> = {};
  /** What is different in an hour or a day, by its start. Unless given, nothing is missing at its end. */
  items: (start: string, unit: string) => Partial<EnergyItem> = () => ({});
  summary: Partial<Summary> = {};
  /** What is different in the curves and in the totals from one date to another. */
  curves: (from: string, to: string) => Partial<Power> = () => ({});
  totals: (from: string, to: string) => Partial<EnergyItem> = () => ({});
  /** Of any time: what was different from usual. */
  events: Periods = { periods: [], truncated: [] };
  extent: Extent = { first_day: '2021-12-25', last_day: '2026-12-24' };
  /** Its clock, if that is not the one of the browser. */
  now: (() => number) | null = null;
  /** Hours by which the homes are ahead of UTC. */
  offset = JAPAN;
  /** Answers to give instead, by method and path. */
  readonly overrides = new Map<string, Answer>();
  readonly requests: string[] = [];
  /** The dates for which the curves and the totals have been asked, in order. */
  readonly dates = { power: [] as string[], energy: [] as string[] };
  /** The periods for which anything has been asked: `power 2026-12-24 2026-12-25`, in order. */
  readonly periods: string[] = [];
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

  #setPassword(username: string, password: string): void {
    const user = this.users[username];
    if (user) user.password = password;
    this.others = 0;
  }

  /** What only the owner of a home can do, and adding one. */
  async #change(name: string, request: Request, sites: Site[]): Promise<Response | null> {
    const [method, path = ''] = name.split(' ');
    const [isSite, id, what, part] =
      /^\/api\/v1\/sites(?:\/(\d+)(?:\/(settings|collectors|devices)(?:\/(\d+))?)?)?$/.exec(path) ??
      [];
    if (isSite === undefined || (method === 'GET' && what !== 'settings')) return null;
    const body = method === 'POST' || method === 'PATCH' ? await request.json() : null;
    if (method !== 'GET') this.changes.push({ name, body });
    if (id === undefined) {
      if (sites.some((site) => site.name === body.name)) return failure(409, 'name_taken');
      const added: Site = { id: 10 + sites.length, ...body, role: 'owner' };
      sites.push(added);
      return json(added, 201);
    }
    const index = sites.findIndex((site) => String(site.id) === id);
    const site = sites[index];
    if (!site) return failure(404, 'not_found');
    if (site.role !== 'owner') return failure(403, 'not_owner');
    if (method === 'PATCH') {
      sites[index] = { ...site, name: body.name };
      return json(sites[index]);
    }
    if (method === 'GET') return json(settingsOf({ ...this.settings, site }));
    const credentials = this.settings.credentials ?? [];
    if (method === 'POST' && what === 'devices') {
      const { other_device, device } = this.settings;
      if (other_device?.key !== body.key || (device?.id ?? null) !== body.replaces) {
        return failure(409, 'device_changed');
      }
      const { product_code, serial_number } = other_device as NonNullable<typeof other_device>;
      const added = { id: 30, product_code, serial_number, bound_at: '2026-12-24T00:00:00Z' };
      this.settings = { ...this.settings, device: added, other_device: null };
      return new Response(null, { status: 204 });
    }
    if (method === 'POST') {
      const added = credentialOf({ id: 20 + credentials.length, name: body.name });
      this.settings = { ...this.settings, credentials: [...credentials, added] };
      return json({ id: added.id, token: `nck_made-up-${added.id}` }, 201);
    }
    this.settings =
      what === 'devices'
        ? { ...this.settings, device: null, had_device: true }
        : { ...this.settings, credentials: credentials.filter((one) => String(one.id) !== part) };
    return new Response(null, { status: 204 });
  }

  /** The limits of the hours, days, months or years from one date to another. */
  *#spans(unit: string | null, date: string, to: string): Generator<[number, number]> {
    const next = (date: string) =>
      unit === 'day' ? addDays(date, 1) : addMonths(date, unit === 'year' ? 12 : 1);
    const end = midnight(to, this.offset);
    if (unit === 'hour') {
      for (let time = midnight(date, this.offset); time < end; time += HOUR_MS) {
        yield [time, time + HOUR_MS];
      }
    } else {
      for (let day = date; day < to; day = next(day)) {
        yield [midnight(day, this.offset), midnight(next(day), this.offset)];
      }
    }
  }

  async #answer(name: string, request: Request): Promise<Response> {
    const { pathname, searchParams } = new URL(request.url);
    const what = pathname.split('/').at(-1);
    const date = searchParams.get('from') ?? '';
    if (what === 'power' || what === 'energy') this.dates[what].push(date);
    const to = searchParams.get('to') ?? addDays(date || '2000-01-01', 1);
    const unit = searchParams.get('unit');
    if (date) this.periods.push([what, date, to, unit].filter(Boolean).join(' '));
    const override = this.overrides.get(name);
    if (override) return override();
    if (name === 'POST /api/v1/auth/login') {
      const { username, password } = await request.json();
      if (this.users[username]?.password !== password) return failure(401, 'invalid_credentials');
      this.user = username;
      return json({ username, is_admin: false });
    }
    if (name.startsWith('POST /api/v1/password-resets/')) {
      const { token, new_password } = await request.json();
      const username = this.links.get(token);
      if (username === undefined) return failure(404, 'invalid_link');
      if (what === 'lookup') return json({ username });
      if (new_password.length < 8) return failure(400, 'password_too_short');
      this.links.delete(token);
      this.#setPassword(username, new_password);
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
    const changed = await this.#change(name, request, user.sites);
    if (changed) return changed;
    if (name === 'GET /api/v1/sites') return json({ sites: user.sites });
    if (name === 'POST /api/v1/account/password') {
      const { current_password, new_password } = await request.json();
      if (user.password !== current_password) return failure(403, 'wrong_password');
      if (new_password.length < 8) return failure(400, 'password_too_short');
      this.#setPassword(this.user ?? '', new_password);
      return json({ username: this.user, is_admin: false });
    }
    if (name === 'DELETE /api/v1/account/sessions') {
      const ended = this.others;
      this.others = 0;
      return json({ ended });
    }
    const id = /^GET \/api\/v1\/sites\/(\d+)\/\w+$/.exec(name)?.[1];
    const site = user.sites.find((site) => String(site.id) === id);
    if (!site) return failure(404, 'not_found');
    const now = this.now?.() ?? Date.now();
    if (what === 'periods') return json(this.events);
    if (what === 'extent') return json(this.extent);
    if (what === 'power') {
      return json(powerOf(date, { ...this.power, ...this.curves(date, to) }, this.offset, to));
    }
    if (what === 'summary') {
      const energy = energyOf(
        ...[date, { ...this.energy, ...this.totals(date, to) }, this.offset, to],
      );
      const energy_until = this.energy.energy_until ?? knownUntil(energy, now);
      return json(summaryOf({ ...energy, energy_until }, this.summary));
    }
    if (what === 'energy') {
      const items: EnergyItem[] = [];
      for (const [from, end] of this.#spans(unit, date, to)) {
        if (from > now) break;
        const start = new Date(from).toISOString();
        const change = this.items(start, unit ?? '');
        const item: EnergyItem = {
          ...energyOf(date, this.energy, this.offset),
          ...change,
          ...{ start, end: new Date(end).toISOString() },
        };
        items.push({ ...item, energy_until: change.energy_until ?? knownUntil(item, now) });
      }
      return json({ items });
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
