import { useQuery } from '@tanstack/react-query';
import { Outlet, useLocation, useMatch, useOutletContext } from 'react-router';
import { type Site, take } from '../api/client';
import { messageFor } from '../api/messages';
import { useVisible } from '../live/useVisible';
import { useUnread } from '../notices/useUnread';
import { ErrorBoundary } from '../pages/ErrorBoundary';
import { Message, Waiting } from '../pages/Message';
import { UpdateNotice } from '../pwa/UpdateNotice';
import { useSession, useStore } from '../session/context';
import { BeforeProvider, useVisited } from '../ui/visited';
import { BottomBar } from './BottomBar';
import { FullViewProvider, useFullViewOfLayout } from './fullView';
import styles from './Layout.module.css';
import { useCollapsed } from './menu';
import { Sidebar } from './Sidebar';
import { findSite, firstSite } from './sites';
import { TopBar } from './TopBar';

/**
 * The frame around everything that is shown after the login. Which parts are visible depends on the
 * width, and only CSS decides about that.
 */
export function Layout() {
  const { api, signal, queries, seenSites } = useSession();
  const store = useStore();
  const { pathname } = useLocation();
  const before = useVisited();
  const isVisible = useVisible();
  const view = useFullViewOfLayout();
  const isCollapsed = useCollapsed();
  const query = useQuery({
    queryKey: ['sites'],
    queryFn: async () => {
      const { sites } = await take(api.GET('/api/v1/sites'));
      for (const site of sites) seenSites.set(site.id, site);
      return sites;
    },
    // Homes are renamed, shared and added elsewhere, also by other people.
    refetchInterval: isVisible ? 60_000 : false,
    // Goes on until it works. It pauses while the page is hidden.
    retry: () => !signal.aborted,
    retryDelay: (failures) => Math.min(1000 * 2 ** failures, 10_000),
  });
  const sites = query.data ?? [];
  const match = useMatch('/sites/:id/*');
  // Beside a screen that belongs to no home, the way back leads to the last one.
  const site = match ? findSite(sites, match.params.id) : firstSite(sites);
  const hasNew = useUnread(site, isVisible && !view.isFull);
  return (
    <div
      className={styles.layout}
      data-menu={view.isFull ? 'none' : isCollapsed ? 'collapsed' : undefined}
    >
      <a href="#main" className={styles.skip}>
        本文へ移動
      </a>
      <TopBar sites={sites} site={site} hasNew={hasNew} />
      {!view.isFull && <Sidebar sites={sites} site={site} hasNew={hasNew} />}
      <main id="main" tabIndex={-1} className={styles.main}>
        {query.data ? (
          <ErrorBoundary address={pathname}>
            <BeforeProvider value={before}>
              <FullViewProvider value={view}>
                <Outlet context={query.data} />
              </FullViewProvider>
            </BeforeProvider>
          </ErrorBoundary>
        ) : query.failureCount > 1 ? (
          <Message
            title="住まいの一覧を表示できません"
            text={`${messageFor(query.failureReason)}つながると自動で表示します。`}
            action={{
              label: 'もう一度試す',
              run: () => void queries.resetQueries({ queryKey: ['sites'] }),
            }}
            // The screen of the account, where that is otherwise, needs the list as well.
            secondAction={{ label: 'ログアウト', run: () => void store.logout() }}
          />
        ) : (
          <Waiting />
        )}
        <UpdateNotice />
      </main>
      {site && <BottomBar site={site} />}
    </div>
  );
}

/** The sites that the user may see. For the screens inside of {@link Layout}. */
export function useSites(): readonly Site[] {
  return useOutletContext<readonly Site[]>();
}
