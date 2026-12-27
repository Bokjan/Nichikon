import { useQuery } from '@tanstack/react-query';
import { type Site, take } from '../api/client';
import { useSession } from '../session/context';

export const postalCodeKey = (site: Site) => ['postal-code', site.id];

/** The postal code of a home, `null` if it has none. Only its owner gets an answer. */
export function usePostalCode(site: Site) {
  const { api } = useSession();
  return useQuery({
    queryKey: postalCodeKey(site),
    queryFn: async () => {
      const params = { path: { id: site.id } };
      return (await take(api.GET('/api/v1/sites/{id}/postal-code', { params }))).postal_code;
    },
  });
}
