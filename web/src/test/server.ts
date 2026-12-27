import { afterEach, expect, vi } from 'vitest';
import type {
  Account,
  Credential,
  EnergyItem,
  Events,
  Extent,
  Invitation,
  Member,
  PasswordSet,
  Periods,
  Power,
  Reading,
  Site,
  SiteNotifications,
  SiteSettings,
  Summary,
  TestResult,
  User,
  Weather,
} from '../api/client';
import { addDays, addMonths } from '../format';
import { sha256 } from '../notifications/encoding';
import { STATE } from './eventSource';

type Answer = (request: Request) => Response | Promise<Response>;

export const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json', ...headers },
  });

export const failure = (status: number, code: string, headers: Record<string, string> = {}) =>
  json({ code }, status, headers);

export const HOME: Site = {
  id: 1,
  name: '自宅',
  role: 'owner',
  shared_by: null,
  timezone: 'Asia/Tokyo',
};
export const PARENTS: Site = { ...HOME, id: 2, name: '実家', role: 'viewer', shared_by: 'carol' };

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
    dischargeable_wh: [],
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
    health_last: null,
    restrained: 0,
    faulty: 0,
    islanded: 0,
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

export const invitationOf = (change: Partial<Invitation> = {}): Invitation => ({
  id: 7,
  note: null,
  issued_by: 'alice',
  created_at: '2026-12-24T00:00:00Z',
  expires_at: '2026-12-31T00:00:00Z',
  ...change,
});

export const accountOf = (username: string, change: Partial<Account> = {}): Account => ({
  username,
  is_admin: false,
  password_set_at: '2026-12-01T11:15:00Z',
  password_set_with_link: false,
  ...change,
});

/** The answer to a new password. */
export const passwordSetOf = (
  account: Account,
  withdrawn_invitations = 0,
  withdrawn_resets = 0,
): PasswordSet => ({
  account,
  withdrawn_invitations,
  withdrawn_resets,
});

/** What an invitation is for: a home, or only an account. */
interface Invited {
  readonly invited_by: string;
  readonly site: Site | null;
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

/** That of a home of which nothing is known. */
export const weatherOf = (change: Partial<Weather> = {}): Weather => ({
  source: null,
  cloud_cover_percent: null,
  precipitation: null,
  intensity: null,
  position: null,
  ...change,
});

/** Stands in for the server at the level of `fetch`: with users, their homes and one cookie. */
export class FakeServer {
  /** What it has been asked for and knows nothing of. A test fails if anything is left here at its end. */
  static readonly unknown: string[] = [];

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
  /** Invitations that still work, by their token. */
  readonly invited = new Map<string, Invited>();
  /** Those among them that the user can see as an owner or an administrator. */
  invitations: Invitation[] = [];
  /** How many of them a new password withdraws, and how many links for a password. */
  withdrawn: [invitations: number, resets: number] = [0, 0];
  /** Users whose password was set with a link. */
  readonly withLink = new Set<string>();
  /** With whom the home is shared. */
  viewers: Member[] = [];
  readonly admins = new Set<string>();
  /** What an administrator sees. */
  accounts: User[] = [];
  reading: Reading | null = null;
  /** What the owner of a home sees. The home itself is that of the list. */
  settings: Partial<SiteSettings> = {};
  /** Where the homes are, by their number. */
  readonly postalCodes = new Map<number, string>();
  weather: Weather = weatherOf();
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
  /** What has happened, and what is older than that. */
  happened: Events = {
    events: [],
    truncated: [],
    older_before: null,
    recorded_since: '2026-12-01T00:00:00Z',
    seen: { events_at: '2026-12-01T00:00:00Z', readings_at: '2026-12-24T03:00:00Z' },
  };
  older: Events['events'] = [];
  /** What the user has said to have seen of it, in order. */
  readonly seen: unknown[] = [];
  /** Whether there is something that the user has not seen. */
  hasNew = false;
  /** What browsers subscribe with. `null` if it sends no notifications. */
  serverKey: string | null = null;
  /** The addresses of the browsers with this session. */
  pushAddresses: string[] = [];
  testResult: TestResult = 'accepted';
  /** What browsers have sent to be registered, in order. */
  readonly registered: {
    address: string;
    origin: string;
    p256dh: string;
    auth: string;
    replaces: string | null;
  }[] = [];
  /** The hashes of the addresses to which a test has gone. */
  readonly tested: string[] = [];
  /** Of what users want to be notified: user and home. An owner has all of it at first, and a viewer nothing. */
  readonly wishes = new Map<string, SiteNotifications>();
  extent: Extent = { first_day: '2021-12-25', last_day: '2026-12-24' };
  /** Its clock, if that is not the one of the browser. */
  now: (() => number) | null = null;
  /** Hours by which the homes are ahead of UTC. */
  offset = JAPAN;
  /** Answers to give instead, by method and path. */
  readonly overrides = new Map<string, Answer>();
  readonly requests: string[] = [];
  /** Those to which the answer was an error, with what it said. */
  readonly refused: string[] = [];
  /** The dates for which the curves and the totals of a single day have been asked, in order. */
  readonly dates = { power: [] as string[], energy: [] as string[] };
  /** The periods for which anything has been asked: `power 2026-12-24 2026-12-25`, in order. */
  readonly periods: string[] = [];
  /** Requests that have been given up by the browser. */
  readonly aborted: string[] = [];

  constructor() {
    vi.stubGlobal('fetch', (target: Request | string, init: RequestInit) =>
      this.#fetch(
        typeof target === 'string' ? new Request(new URL(target, location.href), init) : target,
        init,
      ),
    );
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
        .then(async (response) => {
          if (!response.ok) this.refused.push(`${name} ${await response.clone().text()}`);
          response.headers.set('Date', new Date(this.now?.() ?? Date.now()).toUTCString());
          return response;
        })
        .then(resolve, reject);
    });
  }

  async #forget(hash: string | null): Promise<void> {
    const hashes = await Promise.all(this.pushAddresses.map(sha256));
    this.pushAddresses = this.pushAddresses.filter((_, index) => hashes[index] !== hash);
  }

  /** Notifications of the browser, and what the user wants to know. */
  async #notify(name: string, request: Request, sites: Site[]): Promise<Response | null> {
    const [method, path = ''] = name.split(' ');
    const done = () => new Response(null, { status: 204 });
    const id = /^\/api\/v1\/sites\/(\d+)\/notifications$/.exec(path)?.[1];
    if (id !== undefined) {
      const site = sites.find((site) => String(site.id) === id);
      if (!site) return failure(404, 'not_found');
      const key = `${this.user} ${id}`;
      if (method === 'PUT') {
        this.wishes.set(key, await request.json());
        return done();
      }
      const isOn = site.role === 'owner';
      const usual = {
        fault: isOn,
        islanded: isOn,
        collector_offline: isOn,
        device_not_found: isOn,
      } satisfies SiteNotifications;
      return json(this.wishes.get(key) ?? usual);
    }
    if (!path.startsWith('/api/v1/account/push-subscription')) return null;
    if (method === 'GET') {
      const address_hashes = await Promise.all(this.pushAddresses.map(sha256));
      return json({ server_key: this.serverKey, address_hashes });
    }
    if (this.serverKey === null) return failure(409, 'notifications_not_set_up');
    const body = await request.json();
    if (method === 'PUT') {
      this.registered.push(body);
      await this.#forget(body.replaces);
      if (!this.pushAddresses.includes(body.address)) this.pushAddresses.push(body.address);
      return done();
    }
    if (method === 'DELETE') {
      await this.#forget(body.address_hash);
      return done();
    }
    const hashes = await Promise.all(this.pushAddresses.map(sha256));
    if (!hashes.includes(body.address_hash)) return failure(409, 'not_subscribed');
    this.tested.push(body.address_hash);
    if (this.testResult === 'ended') await this.#forget(body.address_hash);
    return json({ result: this.testResult });
  }

  #setPassword(username: string, password: string, isWithLink: boolean): Response {
    const user = this.users[username];
    if (user) user.password = password;
    this.user = username;
    this.pushAddresses = [];
    this.others = 0;
    this.withLink[isWithLink ? 'add' : 'delete'](username);
    return json(passwordSetOf(this.#account(), ...this.withdrawn));
  }

  #account(): Account {
    const username = this.user ?? '';
    return accountOf(username, {
      is_admin: this.admins.has(username),
      password_set_with_link: this.withLink.has(username),
    });
  }

  /** With whom a home is shared, and what administrators do. */
  async #share(name: string, request: Request, sites: Site[]): Promise<Response | null> {
    const [method, path = ''] = name.split(' ');
    const [isShared, id, what, part] =
      /^\/api\/v1\/(admin|sites\/\d+)\/(membership|members|invitations|users)(?:\/(\d+))?/.exec(
        path,
      ) ?? [];
    if (isShared === undefined) return null;
    const index = sites.findIndex((site) => `sites/${site.id}` === id);
    const role = sites[index]?.role;
    if (id === 'admin' && !this.admins.has(this.user ?? '')) return failure(403, 'not_admin');
    if (id !== 'admin' && !role) return failure(404, 'not_found');
    if (role === 'viewer' && what !== 'membership') return failure(403, 'not_owner');
    const body = method === 'POST' ? await request.json().catch(() => null) : null;
    if (method !== 'GET') this.changes.push({ name, body });
    if (method === 'GET') {
      if (what === 'members') return json({ viewers: this.viewers });
      if (what === 'users') return json({ users: this.accounts });
      return json({ invitations: this.invitations });
    }
    const number = 100 + this.changes.length;
    const token = `made-up-${number}`;
    const { expires_at } = invitationOf();
    if (what === 'users') return json({ token, expires_at }, 201);
    if (method === 'POST') {
      const added = invitationOf({ id: number, note: body.note, issued_by: this.user ?? '' });
      this.invitations = [...this.invitations, added];
      return json({ id: number, token, expires_at }, 201);
    }
    if (what === 'membership') {
      sites.splice(index, 1);
      return new Response(null, { status: 204 });
    }
    const listed: { id: number }[] = what === 'members' ? this.viewers : this.invitations;
    if (!listed.some((one) => String(one.id) === part)) return failure(404, 'not_found');
    this.viewers = this.viewers.filter((one) => what !== 'members' || String(one.id) !== part);
    this.invitations = this.invitations.filter(
      (one) => what !== 'invitations' || String(one.id) !== part,
    );
    return new Response(null, { status: 204 });
  }

  /** Invitations, for those who have the link. */
  async #invite(what: string | undefined, request: Request): Promise<Response> {
    const { token, username, new_password } = await request.json();
    const invited = this.invited.get(token);
    const user = this.users[this.user ?? ''];
    const isMember = (sites: Site[] = []) =>
      !invited?.site || sites.some(({ id }) => id === invited.site?.id);
    if (what === 'accept' && new_password === null) {
      if (!user) return failure(401, 'unauthenticated');
      if (username !== this.user) return failure(409, 'other_user');
    }
    if (!invited) return failure(404, 'invalid_link');
    const { site, invited_by } = invited;
    if (what === 'lookup') {
      return json({
        site_name: site?.name ?? null,
        invited_by,
        expires_at: invitationOf().expires_at,
        already_member: user !== undefined && isMember(user.sites),
      });
    }
    const added: Site[] = site ? [{ ...site, role: 'viewer', shared_by: invited_by }] : [];
    if (new_password === null) {
      if (isMember(user?.sites)) return failure(409, 'already_member');
      user?.sites.push(...added);
    } else {
      const isSame = (name: string) => name.toLowerCase() === username.toLowerCase();
      if (Object.keys(this.users).some(isSame)) return failure(409, 'username_taken');
      this.users[username] = { password: new_password, sites: added };
      this.user = username;
    }
    this.invited.delete(token);
    return json({ account: this.#account(), site_id: site?.id ?? null });
  }

  /** What only the owner of a home can do, and adding one. */
  async #change(name: string, request: Request, sites: Site[]): Promise<Response | null> {
    const [method, path = ''] = name.split(' ');
    const [isSite, id, what, part] =
      /^\/api\/v1\/sites(?:\/(\d+)(?:\/(settings|collectors|devices|postal-code)(?:\/(\d+))?)?)?$/.exec(
        path,
      ) ?? [];
    if (isSite === undefined || (method === 'GET' && what !== 'settings' && what !== 'postal-code'))
      return null;
    const hasBody = ['POST', 'PATCH', 'PUT'].includes(method ?? '');
    const body = hasBody ? await request.json() : null;
    if (method !== 'GET') this.changes.push({ name, body });
    if (id === undefined) {
      if (sites.some((site) => site.name === body.name)) return failure(409, 'name_taken');
      const added: Site = { id: 10 + sites.length, ...body, role: 'owner', shared_by: null };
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
    if (what === 'postal-code') {
      if (method === 'GET') return json({ postal_code: this.postalCodes.get(site.id) ?? null });
      if (method === 'PUT') this.postalCodes.set(site.id, body.postal_code);
      else this.postalCodes.delete(site.id);
      return new Response(null, { status: 204 });
    }
    if (method === 'GET') return json(settingsOf({ ...this.settings, site }));
    const credentials = this.settings.credentials ?? [];
    if (method === 'POST' && what === 'devices') {
      const { other_device, device } = this.settings;
      if (other_device?.key !== body.key || (device?.id ?? null) !== body.replaces) {
        return failure(409, 'device_changed');
      }
      const { product_code, serial_number } = other_device as NonNullable<typeof other_device>;
      const bound_at = '2026-12-24T00:00:00Z';
      const added = { id: 30, product_code, serial_number, bound_at, has_reading: false };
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
    const to = searchParams.get('to') ?? addDays(date || '2000-01-01', 1);
    const unit = searchParams.get('unit');
    if (what === 'power') this.dates.power.push(date);
    if (what === 'energy' && unit === 'day' && to === addDays(date, 1))
      this.dates.energy.push(date);
    if (date) this.periods.push([what, date, to, unit].filter(Boolean).join(' '));
    const override = this.overrides.get(name);
    if (override) return override(request);
    if (name === 'POST /api/v1/auth/login') {
      const { username, password } = await request.json();
      if (this.users[username]?.password !== password) return failure(401, 'invalid_credentials');
      this.user = username;
      // It belongs to the session.
      this.pushAddresses = [];
      return json(this.#account());
    }
    if (name.startsWith('POST /api/v1/password-resets/')) {
      const { token, new_password } = await request.json();
      const username = this.links.get(token);
      if (username === undefined) return failure(404, 'invalid_link');
      if (what === 'lookup') return json({ username });
      if (new_password.length < 8) return failure(400, 'password_too_short');
      this.links.delete(token);
      return this.#setPassword(username, new_password, true);
    }
    if (name.startsWith('POST /api/v1/invitations/')) return this.#invite(what, request);
    if (name === 'POST /api/v1/auth/logout') {
      this.user = null;
      this.pushAddresses = [];
      return new Response(null, { status: 204 });
    }
    const user = this.user === null ? undefined : this.users[this.user];
    if (!user) return failure(401, 'unauthenticated');
    if (name === 'GET /api/v1/account') return json(this.#account());
    const shared = await this.#share(name, request, user.sites);
    if (shared) return shared;
    const notified = await this.#notify(name, request, user.sites);
    if (notified) return notified;
    const changed = await this.#change(name, request, user.sites);
    if (changed) return changed;
    if (name === 'GET /api/v1/sites') return json({ sites: user.sites });
    if (name === 'POST /api/v1/account/password') {
      const { current_password, new_password } = await request.json();
      if (user.password !== current_password) return failure(403, 'wrong_password');
      if (new_password.length < 8) return failure(400, 'password_too_short');
      return this.#setPassword(this.user ?? '', new_password, false);
    }
    if (name === 'DELETE /api/v1/account/sessions') {
      const ended = this.others;
      this.others = 0;
      return json({ ended });
    }
    const [, method, id, part] = /^(\w+) \/api\/v1\/sites\/(\d+)\/(.+)$/.exec(name) ?? [];
    if (id === undefined) return this.#fail(name);
    const site = user.sites.find((site) => String(site.id) === id);
    if (!site) return failure(404, 'not_found');
    const wanted = `${method} ${part}`;
    if (wanted === 'PUT events/seen') {
      this.seen.push(await request.json());
      this.hasNew = false;
      return new Response(null, { status: 204 });
    }
    if (wanted === 'GET events/unread') return json({ has_new: this.hasNew });
    if (wanted === 'GET events') {
      return searchParams.has('before')
        ? json({ ...this.happened, events: this.older, older_before: null, seen: null })
        : json(this.happened);
    }
    const now = this.now?.() ?? Date.now();
    if (wanted === 'GET periods') return json(this.events);
    if (wanted === 'GET weather') return json(this.weather);
    if (wanted === 'GET extent') return json(this.extent);
    if (wanted === 'GET power') {
      return json(powerOf(date, { ...this.power, ...this.curves(date, to) }, this.offset, to));
    }
    if (wanted === 'GET summary') {
      const energy = energyOf(
        ...[date, { ...this.energy, ...this.totals(date, to) }, this.offset, to],
      );
      const energy_until = this.energy.energy_until ?? knownUntil(energy, now);
      return json(summaryOf({ ...energy, energy_until }, this.summary));
    }
    if (wanted === 'GET energy') {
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
    if (wanted === 'GET current') return json({ site, ...STATE, reading: this.reading });
    return this.#fail(name);
  }

  /** The program takes this for a bad connection and tries again, which a test may not notice. So it is written down. */
  #fail(name: string): never {
    FakeServer.unknown.push(name);
    throw new Error(`the made-up server knows nothing of ${name}`);
  }
}

afterEach(() => {
  expect(FakeServer.unknown.splice(0), 'asked of the made-up server without an answer').toEqual([]);
});

/** An answer that comes when the test wants it to. */
export function later() {
  let answer: (response: Response) => void = () => {};
  const response = new Promise<Response>((resolve) => {
    answer = resolve;
  });
  return { answer, wait: () => response };
}
