import { act, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import app from './App.tsx?raw';
import type { Site } from './api/client';
import { INVITATION_PAGE, RESET_PAGE } from './links';
import { heading, openApp } from './test/app';
import { FakeEventSource } from './test/eventSource';
import { FakeServer, HOME } from './test/server';

/*
 * What everybody finds at each address, also at one that was typed by hand, and in the menu. What the server
 * answers to whom is tested in crates/server/tests/integration/permissions.rs.
 */

type Role = 'nobody' | 'stranger' | 'elsewhere' | 'viewer' | 'owner' | 'admin' | 'admin and viewer';

const VIEWED: Site = { ...HOME, role: 'viewer', shared_by: 'alice' };
/** All that a user sees of the server. The first home is that of the addresses below. */
const ROLES: Record<Exclude<Role, 'nobody'>, { sites: Site[]; isAdmin?: true }> = {
  stranger: { sites: [] },
  elsewhere: { sites: [{ ...HOME, id: 2, name: '別荘' }] },
  viewer: { sites: [VIEWED] },
  owner: { sites: [HOME] },
  admin: { sites: [], isAdmin: true },
  'admin and viewer': { sites: [VIEWED], isAdmin: true },
};

const LOGIN = 'ログイン';
const NO_PAGE = 'ページが見つかりません';
const NO_SITE = '住まいが見つかりません';
const NO_SITES = '表示できる住まいがありません';
const NOT_OWNER = 'この画面を使えるのは所有者だけです';

/** The heading of each screen. A single one is the same for all who are logged in. */
const PAGES: [
  path: string,
  nobody: string,
  headings: string | Record<Exclude<Role, 'nobody'>, string>,
][] = [
  [
    '/',
    LOGIN,
    {
      stranger: NO_SITES,
      elsewhere: '別荘',
      viewer: '自宅',
      owner: '自宅',
      admin: NO_SITES,
      'admin and viewer': '自宅',
    },
  ],
  [
    '/login',
    LOGIN,
    {
      stranger: NO_SITES,
      elsewhere: '別荘',
      viewer: '自宅',
      owner: '自宅',
      admin: NO_SITES,
      'admin and viewer': '自宅',
    },
  ],
  ['/sites/1', LOGIN, ofSite('自宅', '自宅')],
  ['/sites/1/history', LOGIN, ofSite('自宅の履歴', '自宅の履歴')],
  ['/sites/1/notices', LOGIN, ofSite('自宅のお知らせ', '自宅のお知らせ')],
  ...['2026年11月', '2025年'].map((name): (typeof PAGES)[number] => [
    `/sites/1/history/report/${name === '2025年' ? '2025' : '2026-11'}`,
    LOGIN,
    ofSite(`${name}のレポート`, `${name}のレポート`),
  ]),
  ['/sites/1/settings', LOGIN, ofSite('自宅の設定', NOT_OWNER)],
  ['/sites/1/settings/setup', LOGIN, ofSite('自宅の準備', NOT_OWNER)],
  ['/account', LOGIN, 'アカウント'],
  ['/account/new-home', LOGIN, '住まいを追加'],
  ['/account/password', LOGIN, 'パスワードの変更'],
  ['/account/notifications', LOGIN, '通知'],
  [
    '/admin',
    LOGIN,
    {
      stranger: NO_PAGE,
      elsewhere: NO_PAGE,
      viewer: NO_PAGE,
      owner: NO_PAGE,
      admin: 'サーバーの管理',
      'admin and viewer': 'サーバーの管理',
    },
  ],
  ['/licenses', LOGIN, 'ライセンス'],
  ['/nothing', LOGIN, NO_PAGE],
  // Without the secret that belongs to them.
  [RESET_PAGE, 'このリンクは使えません', 'このリンクは使えません'],
  [INVITATION_PAGE, 'この招待リンクは使えません', 'この招待リンクは使えません'],
];

/** A home that others do not see. An administrator is no exception. */
function ofSite(owner: string, viewer: string) {
  return {
    stranger: NO_SITE,
    elsewhere: NO_SITE,
    viewer,
    owner,
    admin: NO_SITE,
    'admin and viewer': viewer,
  };
}

const ACCOUNT = 'アカウント /account';
const ADMIN = 'サーバーの管理 /admin';
const screens = (id: number) => [
  `現在 /sites/${id}`,
  `履歴 /sites/${id}/history`,
  `お知らせ /sites/${id}/notices`,
];
const settings = (id: number) => `設定 /sites/${id}/settings`;

/** The links beside the screen, at the first address. Those to the account have the name of the user as well. */
const MENU: Record<Role, string[]> = {
  nobody: [],
  stranger: [ACCOUNT],
  elsewhere: [ACCOUNT, ...screens(2), settings(2)],
  viewer: [ACCOUNT, ...screens(1)],
  owner: [ACCOUNT, ...screens(1), settings(1)],
  admin: [ACCOUNT, ADMIN],
  'admin and viewer': [ACCOUNT, ADMIN, ...screens(1)],
};

let server: FakeServer;

beforeEach(() => {
  vi.stubGlobal('EventSource', FakeEventSource);
  server = new FakeServer();
  server.overrides.set('GET /licenses.txt', () => new Response('MIT'));
});

const roles = Object.keys(MENU) as Role[];

function enter(role: Role) {
  if (role === 'nobody') return;
  const { sites, isAdmin } = ROLES[role];
  server.users[role] = { password: '', sites: [...sites] };
  if (isAdmin) server.admins.add(role);
  server.user = role;
}

const links = () => screen.queryAllByRole<HTMLAnchorElement>('link', { hidden: true });
const pathOf = (link: HTMLAnchorElement) => link.getAttribute('href') ?? '';

/** Whether anything is still being asked for. Counting is enough, because the answers come at once. */
async function settle() {
  let before = -1;
  while (before !== server.requests.length) {
    before = server.requests.length;
    await act(() => new Promise((resolve) => setTimeout(resolve, 5)));
  }
}

it('covers every address of the program', () => {
  const routes = [...app.matchAll(/<Route\s+path="([^"]+)"/g)].flatMap(([, path = '']) => {
    if (path === '*') return '/nothing';
    const ofSite = path.replace(':id', '1');
    // A month and a year look different.
    if (ofSite.endsWith('/report/:period')) {
      return ['2026-11', '2025'].map((period) => ofSite.replace(':period', period));
    }
    return ofSite.replace(/\/:.*/, '');
  });
  expect(routes.length).toBeGreaterThan(9);
  const covered = PAGES.map(([path]) => path);
  expect([...routes, '/', RESET_PAGE, INVITATION_PAGE].sort()).toEqual(covered.sort());
});

describe.each(roles)('%s', (role) => {
  beforeEach(() => enter(role));

  it.each(PAGES)('gets the right screen at %s', async (path, nobody, headings) => {
    // Without any, there is no report.
    server.energy = { has_data: true };
    openApp(path);
    const others = (role: Exclude<Role, 'nobody'>) =>
      typeof headings === 'string' ? headings : headings[role];
    await heading(role === 'nobody' ? nobody : others(role));
    await settle();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    // Only about a home does the server have to be asked. The rest is known from the account.
    if (role !== 'nobody' && !path.includes('/settings')) expect(server.refused).toEqual([]);
  });

  it('finds where the home is only as its owner, also by the address', async () => {
    server.postalCodes.set(HOME.id, '1000001');
    openApp('/sites/1/settings/postal-code');
    const others = role === 'nobody' ? LOGIN : role.includes('viewer') ? NOT_OWNER : NO_SITE;
    await heading(role === 'owner' ? '郵便番号' : others);
    await settle();
    const field = screen.queryByRole<HTMLInputElement>('textbox', { name: '郵便番号' });
    expect(field?.value ?? null).toBe(role === 'owner' ? '100-0001' : null);
    if (role !== 'owner') {
      expect(document.body.textContent).not.toMatch(/郵便番号|100-?0001/);
      expect(server.count('GET /api/v1/sites/1/postal-code')).toBe(0);
    }
  });

  // A viewer is not told either that the sharing has ended, because it has not.
  it.each([
    '/sites/99',
    '/sites/01',
    '/sites/01/history',
    '/sites/01/settings',
    '/sites/x/settings',
  ])('finds no home at %s', async (path) => {
    openApp(path);
    await heading(role === 'nobody' ? LOGIN : NO_SITE);
  });

  it('sees only screens in the menu that are for that role, and nothing on them is refused', async () => {
    const { go } = openApp('/');
    await waitFor(() => screen.getByRole('heading', { level: 1 }));
    await settle();
    const menu = links().filter((link) => !link.closest('main') && !pathOf(link).startsWith('#'));
    const initial = role.slice(0, 1).toUpperCase();
    const names = menu.map((link) =>
      `${link.getAttribute('aria-label') ?? link.textContent} ${pathOf(link)}`
        .replace(`${initial}${role} `, '')
        .replace(`（${role}）`, ''),
    );
    expect([...new Set(names)].sort()).toEqual([...MENU[role]].sort());

    // From there, everything that a link leads to.
    // Asking who is there is how somebody finds out that it is nobody.
    const known = role === 'nobody' ? server.refused.length : 0;
    const open = links().map(pathOf);
    const seen = new Set<string>();
    for (let path = open.pop(); path !== undefined; path = open.pop()) {
      if (!path.startsWith('/') || seen.has(path)) continue;
      seen.add(path);
      act(() => go(path));
      await waitFor(() => screen.getByRole('heading', { level: 1 }));
      await settle();
      const title = screen.getByRole('heading', { level: 1 }).textContent;
      expect([NO_PAGE, NO_SITE, NOT_OWNER], path).not.toContain(title);
      open.push(...links().map(pathOf));
    }
    expect(server.refused.slice(known)).toEqual([]);
    if (role !== 'nobody') expect(seen).toContain('/account/password');
  });
});
