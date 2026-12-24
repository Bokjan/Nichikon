import { useQuery } from '@tanstack/react-query';
import { type SiteSettings, take } from '../api/client';
import { useVisible } from '../live/useVisible';
import { useSession } from '../session/context';

/**
 * The settings of a home, asked for again and again while the page is visible. What is shown here changes
 * because somebody does something elsewhere, such as starting a collector.
 */
export function useSettings(id: number, intervalMs: number) {
  const { api } = useSession();
  const isVisible = useVisible();
  return useQuery<SiteSettings>({
    queryKey: ['settings', id],
    queryFn: () => take(api.GET('/api/v1/sites/{id}/settings', { params: { path: { id } } })),
    refetchInterval: isVisible ? intervalMs : false,
  });
}
