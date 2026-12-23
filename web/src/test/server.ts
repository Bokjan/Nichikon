import { vi } from 'vitest';
import type { Reading, Site } from '../api/client';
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

/** Stands in for the server at the level of `fetch`: with users, their homes and one cookie. */
export class FakeServer {
  users: Record<string, { password: string; sites: Site[] }> = {
    alice: { password: 'secret', sites: [HOME, PARENTS] },
    bob: { password: 'hidden', sites: [{ ...HOME, id: 3, name: '別荘' }] },
  };
  /** Who is logged in according to the cookie. */
  user: string | null = null;
  reading: Reading | null = null;
  /** Answers to give instead, by method and path. */
  readonly overrides = new Map<string, Answer>();
  readonly requests: string[] = [];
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
      Promise.resolve(this.#answer(name, request)).then(resolve, reject);
    });
  }

  async #answer(name: string, request: Request): Promise<Response> {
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
    const id = /^GET \/api\/v1\/sites\/(\d+)\/current$/.exec(name)?.[1];
    const site = user.sites.find((site) => String(site.id) === id);
    return site ? json({ site, ...STATE, reading: this.reading }) : failure(404, 'not_found');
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
