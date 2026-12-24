import { useQuery } from '@tanstack/react-query';
import { type Site, take } from '../api/client';
import { useVisible } from '../live/useVisible';
import { useSession } from '../session/context';

/** Somebody may accept an invitation while its owner is looking. */
const INTERVAL_MS = 15_000;

export const sharingKey = (site: Site) => ['sharing', site.id];

/** Who else can see a home, and the invitations for it that have not been used. Only its owner may ask. */
export function useSharing(site: Site) {
  const { api } = useSession();
  const isVisible = useVisible();
  const params = { path: { id: site.id } };
  return useQuery({
    queryKey: sharingKey(site),
    // Together, because an invitation that is used leaves one list for the other.
    queryFn: async () => {
      const [{ invitations }, { viewers }] = await Promise.all([
        take(api.GET('/api/v1/sites/{id}/invitations', { params })),
        take(api.GET('/api/v1/sites/{id}/members', { params })),
      ]);
      return { invitations, viewers };
    },
    refetchInterval: isVisible ? INTERVAL_MS : false,
  });
}
