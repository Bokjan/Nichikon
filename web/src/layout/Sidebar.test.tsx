import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { heading, openApp } from '../test/app';
import { FakeServer, HOME, PARENTS } from '../test/server';

const KEY = 'nichikon.menu';
/** Another one with the same name, which is shared as well. */
const DAVES = { ...PARENTS, id: 3, shared_by: 'dave' };

let server: FakeServer;

beforeEach(() => {
  server = new FakeServer();
  server.user = 'alice';
});

/** The one at the side. That of a phone is beside it, and a style sheet hides one of them. */
const sidebar = () => document.querySelector('[class*=_sidebar_]') as HTMLElement;
const menu = () => within(sidebar());
const toggle = () => menu().getByRole('button', { name: /^メニューを/ });
const switcher = () => menu().getByRole('button', { name: /住まい/ });
const homes = () => within(menu().getByRole('navigation', { name: '住まい' }));
/** Names as a screen reader has them: not with what is only decoration. */
const names = (role: string) =>
  menu()
    .getAllByRole(role)
    .map((one) => {
      const copy = one.cloneNode(true) as HTMLElement;
      for (const other of copy.querySelectorAll('[aria-hidden]')) other.remove();
      return copy.textContent;
    });
const tips = () => [...sidebar().querySelectorAll('[class*=_tip_]')].map((one) => one.textContent);
const isCollapsed = () => {
  const isCollapsed = 'collapsed' in sidebar().dataset;
  // The room beside it has to be the same.
  expect(sidebar().parentElement?.dataset.menu).toBe(isCollapsed ? 'collapsed' : undefined);
  return isCollapsed;
};

describe('the button that collapses the menu', () => {
  it('keeps its place and the focus, and says what it does', async () => {
    const { user } = openApp('/sites/1');
    await heading('自宅');
    const button = toggle();
    expect([button.textContent, isCollapsed(), tips()]).toEqual(['メニューを畳む', false, []]);
    act(() => button.focus());
    await user.keyboard('{Enter}');
    expect(isCollapsed()).toBe(true);
    expect([toggle(), document.activeElement]).toEqual([button, button]);
    expect(names('button')).toEqual(['住まい 自宅', 'メニューを広げる']);
    await user.keyboard(' ');
    expect([isCollapsed(), document.activeElement]).toEqual([false, button]);
    expect(names('button')).toEqual(['住まい 自宅', 'メニューを畳む']);
  });

  it('takes no word from screen readers, and shows them beside the icons', async () => {
    server.admins.add('alice');
    const { user } = openApp('/sites/1/history');
    await heading('自宅の履歴');
    const links = names('link');
    expect(links).toEqual([
      '現在',
      '履歴',
      'お知らせ',
      '設定',
      'サーバーの管理',
      'alice アカウント',
    ]);
    const landmarks = () =>
      menu()
        .getAllByRole('navigation')
        .map((one) => one.getAttribute('aria-label'));
    expect(landmarks()).toEqual(['住まい', 'メニュー']);
    await user.click(toggle());
    expect(names('link')).toEqual(links);
    expect(landmarks()).toEqual(['住まい', 'メニュー']);
    expect(menu().getByRole('link', { current: 'page' }).textContent).toContain('履歴');
    expect(tips()).toEqual([
      ...['自宅', '現在', '履歴', 'お知らせ', '設定', 'メニューを広げる', 'サーバーの管理'],
      'アカウント（alice）',
    ]);
    for (const tip of sidebar().querySelectorAll('[class*=_tip_]')) {
      expect(tip.getAttribute('aria-hidden')).toBe('true');
    }
  });

  it('has the names beside their icons, also when the menu is scrolled', async () => {
    localStorage.setItem(KEY, 'collapsed');
    const { user } = openApp('/sites/1');
    await heading('自宅');
    const link = menu().getByRole('link', { name: '履歴' });
    const tip = link.querySelector<HTMLElement>('[class*=_tip_]');
    const place = vi.spyOn(link, 'getBoundingClientRect');
    place.mockReturnValue({ top: 200, height: 44 } as DOMRect);
    await user.hover(link);
    expect(tip?.style.top).toBe('222px');
    place.mockReturnValue({ top: 150, height: 44 } as DOMRect);
    fireEvent.scroll(sidebar());
    expect(tip?.style.top).toBe('172px');
    place.mockReturnValue({ top: 100, height: 44 } as DOMRect);
    act(() => link.focus());
    expect(tip?.style.top).toBe('122px');
    // That of the button is there as soon as it was pressed.
    const button = toggle();
    await user.click(button);
    vi.spyOn(button, 'getBoundingClientRect').mockReturnValue({ top: 700, height: 44 } as DOMRect);
    act(() => button.focus());
    await user.keyboard('{Enter}');
    expect(button.querySelector<HTMLElement>('[class*=_tip_]')?.style.top).toBe('722px');
  });

  it('is for every screen, and for the next time', async () => {
    localStorage.setItem(KEY, 'collapsed');
    const { go, user } = openApp('/account');
    // From the beginning, and not only when something has arrived.
    const seen: boolean[] = [];
    const look = new MutationObserver(() => sidebar() && seen.push(isCollapsed()));
    look.observe(document.body, { childList: true, subtree: true });
    await heading('アカウント');
    look.disconnect();
    expect(new Set(seen)).toEqual(new Set([true]));
    for (const [path, title] of [
      ['/sites/1', '自宅'],
      ['/sites/2/history', '実家の履歴'],
      ['/sites/1/settings', '自宅の設定'],
    ] as const) {
      act(() => void go(path));
      await heading(title);
      expect(isCollapsed()).toBe(true);
    }
    await user.click(toggle());
    expect(localStorage.getItem(KEY)).not.toBe('collapsed');
  });

  it('works where nothing can be stored, and follows another tab', async () => {
    const refuse = () => {
      throw new DOMException('refused', 'SecurityError');
    };
    const get = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(refuse);
    const set = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(refuse);
    const { user, go } = openApp('/sites/1');
    await heading('自宅');
    await user.click(toggle());
    expect(isCollapsed()).toBe(true);
    act(() => void go('/account'));
    await heading('アカウント');
    expect(isCollapsed()).toBe(true);
    get.mockRestore();
    set.mockRestore();
    await user.click(toggle());
    expect(isCollapsed()).toBe(false);
    localStorage.setItem(KEY, 'collapsed');
    act(() => void window.dispatchEvent(new StorageEvent('storage', { key: KEY })));
    expect(isCollapsed()).toBe(true);
  });
});

describe('the homes in the menu', () => {
  it('are a list that opens at the chosen one, and gives the focus on', async () => {
    const { user, path } = openApp('/sites/2/history');
    await heading('実家の履歴');
    expect(names('heading')).toEqual(['住まい 実家']);
    expect(homes().queryAllByRole('link')).toEqual([]);
    await user.click(switcher());
    expect(switcher().getAttribute('aria-expanded')).toBe('true');
    const [own, parents] = homes().getAllByRole('link');
    expect(document.getElementById(switcher().getAttribute('aria-controls') ?? '')).toBe(
      parents?.closest('[id]'),
    );
    expect([own, parents].map((link) => link?.getAttribute('aria-current'))).toEqual([
      null,
      'page',
    ]);
    expect(document.activeElement).toBe(parents);
    await user.click(own as HTMLElement);
    const title = await heading('自宅の履歴');
    expect(path()).toBe('/sites/1/history');
    expect(homes().queryAllByRole('link')).toEqual([]);
    await waitFor(() => expect(document.activeElement).toBe(title));
  });

  it('are used with the keyboard, also beside the icons', async () => {
    localStorage.setItem(KEY, 'collapsed');
    const { user, path } = openApp('/sites/1');
    await heading('自宅');
    act(() => switcher().focus());
    await user.keyboard('{Enter}');
    const [own, parents] = homes().getAllByRole('link');
    expect(document.activeElement).toBe(own);
    await user.keyboard('{ArrowUp}');
    expect(document.activeElement).toBe(own);
    await user.keyboard('{ArrowDown}{ArrowDown}');
    expect(document.activeElement).toBe(parents);
    await user.keyboard('{Escape}');
    expect(homes().queryAllByRole('link')).toEqual([]);
    expect(document.activeElement).toBe(switcher());
    await user.keyboard('{Enter}{ArrowDown}{Enter}');
    await heading('実家');
    expect(path()).toBe('/sites/2');
  });

  it('are gone after a press or a step to something else', async () => {
    const { user } = openApp('/sites/1');
    await heading('自宅');
    const isOpen = () => homes().queryAllByRole('link').length > 0;
    for (const away of [
      () => user.click(switcher()),
      () => user.click(screen.getByRole('main')),
      () => user.keyboard('{Shift>}{Tab}{Tab}{/Shift}'),
      () => user.keyboard('{Tab}{Tab}'),
      () => act(() => void window.dispatchEvent(new Event('resize'))),
    ]) {
      await user.click(switcher());
      expect(isOpen()).toBe(true);
      await away();
      expect(isOpen()).toBe(false);
    }
  });

  it('are not chosen by the second press of a double click', async () => {
    const { user, path } = openApp('/sites/2');
    await heading('実家');
    await user.dblClick(switcher());
    expect(homes().queryAllByRole('link')).toEqual([]);
    expect(path()).toBe('/sites/2');
  });

  it('have a tick on a screen that belongs to none, where no link leads to that screen', async () => {
    localStorage.setItem('nichikon.site', '2');
    const { user } = openApp('/account');
    await heading('アカウント');
    expect(names('heading')).toEqual(['住まい 実家']);
    await user.click(switcher());
    expect(homes().getAllByRole('link', { current: true })).toHaveLength(1);
    expect(homes().getByRole('link', { current: true }).textContent).toBe('実家 共有');
    expect(homes().queryByRole('link', { current: 'page' })).toBeNull();
  });

  it('say whose they are if two have the same name', async () => {
    server.users.alice = { password: '', sites: [HOME, PARENTS, DAVES] };
    const { user } = openApp('/sites/3');
    await heading('実家');
    expect(names('heading')).toEqual(['daveさんの住まい 実家']);
    await user.click(toggle());
    expect(tips()[0]).toBe('実家（daveさん）');
    // With the same words for screen readers.
    expect(names('heading')).toEqual(['daveさんの住まい 実家']);
    await user.click(toggle());
    await user.click(switcher());
    expect(
      homes()
        .getAllByRole('link')
        .map((link) => link.textContent),
    ).toEqual(['自宅 ', '実家 共有carolさん', '実家 共有daveさん']);
  });

  it('keep the focus in the list when the one that has it is no longer shared', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    server.users.alice = { password: '', sites: [HOME, PARENTS, DAVES] };
    openApp('/sites/1');
    await heading('自宅');
    fireEvent.click(switcher());
    const press = (key: string) => fireEvent.keyDown(document.activeElement as Element, { key });
    for (let i = 0; i < 2; i++) press('ArrowDown');
    expect(document.activeElement?.textContent).toContain('dave');
    server.users.alice = { password: '', sites: [HOME, PARENTS] };
    // It is asked for once a minute.
    await act(() => vi.advanceTimersByTimeAsync(61_000));
    const [own, parents] = homes().getAllByRole('link');
    expect(homes().getAllByRole('link')).toHaveLength(2);
    expect(document.activeElement).toBe(own);
    press('ArrowDown');
    expect(document.activeElement).toBe(parents);
    press('Escape');
    expect(homes().queryAllByRole('link')).toEqual([]);
    expect(document.activeElement).toBe(switcher());
  });

  it('can be chosen where there is none at the address', async () => {
    const { user } = openApp('/sites/99');
    await heading('住まいが見つかりません');
    expect(names('heading')).toEqual(['住まい 住まいを選ぶ']);
    await user.click(switcher());
    const [own] = homes().getAllByRole('link');
    expect(document.activeElement).toBe(own);
    await user.click(own as HTMLElement);
    await heading('自宅');
  });

  it('are left out if there is only one', async () => {
    server.users.alice = { password: '', sites: [HOME] };
    openApp('/sites/1');
    await heading('自宅');
    expect(menu().queryByRole('heading')).toBeNull();
    expect(names('link')).toEqual(['現在', '履歴', 'お知らせ', '設定', 'alice アカウント']);
    expect(toggle()).toBeDefined();
  });
});
