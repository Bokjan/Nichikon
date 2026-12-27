import { useQuery } from '@tanstack/react-query';
import { ApiError, isTemporary } from '../api/errors';
import { messageFor } from '../api/messages';
import { Waiting } from '../ui/Message';
import { Page } from '../ui/Page';
import { Section } from '../ui/Section';
import ui from '../ui/ui.module.css';
import { DataCredits } from './DataCredits';
import styles from './LicencesPage.module.css';

/**
 * Where data is from, which is always there, and the licence texts of the libraries. The texts are not a link to the
 * file itself: a program on the home screen has no button that leads back from there. Only the build writes the file;
 * `pnpm dev` has none.
 */
export function LicencesPage() {
  const { data, error, refetch } = useQuery({
    queryKey: ['licences'],
    queryFn: async ({ signal }) => {
      const response = await fetch('/licenses.txt', { signal }).catch((error) => {
        signal.throwIfAborted();
        throw error instanceof Error ? new ApiError('network') : error;
      });
      const isText = response.headers.get('Content-Type')?.startsWith('text/plain');
      if (!response.ok || !isText) throw new ApiError('unexpected');
      return response.text();
    },
    staleTime: Number.POSITIVE_INFINITY,
    retry: (failures, error) => failures < 2 && isTemporary(error),
  });
  return (
    <Page title="ライセンス" back={{ to: '/account', label: 'アカウント' }}>
      <DataCredits />
      {data !== undefined ? (
        // biome-ignore lint/a11y/noNoninteractiveTabindex: it can be wider than the screen, and has to be scrolled
        <pre className={`${ui.card} ${styles.text}`} lang="en" tabIndex={0}>
          {data}
        </pre>
      ) : error ? (
        <Section title="ソフトウェアのライセンスを表示できません">
          <p role="alert">{messageFor(error)}</p>
          <div>
            <button type="button" className={ui.action} onClick={() => void refetch()}>
              もう一度試す
            </button>
          </div>
        </Section>
      ) : (
        <Waiting />
      )}
    </Page>
  );
}
