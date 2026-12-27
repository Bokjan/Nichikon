import { type QueryClient, useQuery } from '@tanstack/react-query';
import { useEffect, useMemo } from 'react';
import { type Site, take, type Weather } from '../api/client';
import { elapsedSince, type Moment, now } from '../live/clock';
import { useSession } from '../session/context';
import { useShownPicture } from './usePicture';

const MINUTE_MS = 60_000;
/*
 * The full minutes are when this looks. An answer comes some time after one, so each of these is a little less than what
 * is meant: a quarter of an hour, in which the server asks nobody anew either, and a minute.
 */
const USUAL_MS = 14.5 * MINUTE_MS;
const SOON_MS = 0.75 * MINUTE_MS;
/** After this, the sky can be another one. */
const OLD_MS = 30 * MINUTE_MS;

const keyOf = (id: number) => ['weather', id];

interface Fetched {
  readonly value: Weather;
  readonly at: Moment;
}

/** The server did not wait for the weather service, or could not reach it. A minute later it often has an answer. */
const isPreliminary = ({ source, position }: Weather) => position !== null && source !== 'forecast';

const isDue = ({ value, at }: Fetched) =>
  elapsedSince(at) >= (isPreliminary(value) ? SOON_MS : USUAL_MS);

/**
 * The weather at a home, `null` as long as nothing is known. Asked for only while the picture that shows it is shown.
 * If there is no answer, it is as if nothing were known, and nobody is told: it is only decoration.
 *
 * `canFetch` has to be false while nobody is looking. An old answer only keeps where the home is, for the sun and the
 * moon, since that does not change with time.
 */
export function useWeather(site: Site, minute: number, canFetch: boolean): Weather | null {
  const { api } = useSession();
  const isWanted = useShownPicture().shown.hasWeather === true && canFetch;
  const { data, refetch } = useQuery({
    queryKey: keyOf(site.id),
    queryFn: async (): Promise<Fetched> => {
      const params = { path: { id: site.id } };
      return { value: await take(api.GET('/api/v1/sites/{id}/weather', { params })), at: now() };
    },
    enabled: isWanted,
    staleTime: Number.POSITIVE_INFINITY,
    // Who comes back from another screen sees the same sky as before, and at once.
    gcTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: each minute, and at once when somebody looks again
  useEffect(() => {
    if (isWanted && (!data || isDue(data))) void refetch({ cancelRefetch: false });
  }, [isWanted, minute, refetch]);
  const value = data?.value ?? null;
  const isOld = data !== undefined && elapsedSince(data.at) >= OLD_MS;
  return useMemo(
    () => (value && isOld ? { ...UNKNOWN, position: value.position } : value),
    [value, isOld],
  );
}

const UNKNOWN = {
  source: null,
  cloud_cover_percent: null,
  precipitation: null,
  intensity: null,
} as const;

/** The home is elsewhere now, as far as the server knows. An answer that is still on its way does not count either. */
export function forgetWeather(queries: QueryClient, { id }: Site): void {
  queries.removeQueries({ queryKey: keyOf(id) });
}
