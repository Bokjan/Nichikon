import { useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo } from 'react';
import type { EnergyItem, Power, Site } from '../api/client';
import { take } from '../api/client';
import { fetchEnergyOfDay, findToday, isWithin } from '../energy/today';
import { type Fetched, OLD_MS, type Part, useUpdates } from '../energy/update';
import { addDays } from '../format';
import { elapsedSince, now } from '../live/clock';
import { useSession } from '../session/context';
import type { Session } from '../session/session';

export interface Today {
  readonly power: Part<Power>;
  readonly energy: Part<EnergyItem>;
}

/**
 * The present day at the home: fetched at once, whenever somebody starts to look, and then once a
 * minute. The curves and the totals do not wait for each other, and one can fail without the other.
 *
 * `canFetch` says that somebody is looking and the server can be reached. `minute` is the present
 * one: the day ends with it, whether or not there is a new one.
 */
export function useToday(site: Site, canFetch: boolean, minute: number): Today {
  const { clock } = useSession();
  const [power, fetchPower] = usePart(POWER, site, canFetch, minute);
  const [energy, fetchEnergy] = usePart(ENERGY, site, canFetch, minute);

  const update = useCallback(() => {
    // One that is still under way is as good as a new one.
    void fetchPower({ cancelRefetch: false });
    void fetchEnergy({ cancelRefetch: false });
  }, [fetchPower, fetchEnergy]);
  useUpdates(canFetch, clock, update);

  return { power, energy };
}

/** How a part is fetched for a date. */
interface Source<T> {
  readonly name: string;
  readonly fetch: (session: Session, id: number, date: string) => Promise<T | null>;
}

const POWER: Source<Power> = {
  name: 'power',
  fetch: ({ api }, id, date) => {
    const query = { from: date, to: addDays(date, 1) };
    return take(api.GET('/api/v1/sites/{id}/power', { params: { path: { id }, query } }));
  },
};

const ENERGY: Source<EnergyItem> = { name: 'energy', fetch: fetchEnergyOfDay };

type Limits = Pick<Power, 'start' | 'end'>;

function usePart<T extends Limits>(
  source: Source<T>,
  site: Site,
  canFetch: boolean,
  minute: number,
) {
  const session = useSession();
  const { data, refetch, errorUpdatedAt, dataUpdatedAt } = useQuery({
    queryKey: ['today', site.id, source.name],
    queryFn: async (): Promise<Fetched<T>> => {
      const fetchDay = (date: string) => source.fetch(session, site.id, date);
      const { day } = await findToday(session.clock, site.timezone, fetchDay);
      return { value: day, at: now(), time: session.clock.now() };
    },
    // Only the effects decide when.
    enabled: false,
  });

  const isOver = data !== undefined && !isWithin(data.value, minute);
  useEffect(() => {
    // Without waiting for the next time that something is fetched anyway.
    if (canFetch && isOver) void refetch({ cancelRefetch: false });
  }, [canFetch, isOver, refetch]);

  const value = data && !isOver ? data.value : null;
  const time = data && value ? data.time : null;
  const asOf = data && elapsedSince(data.at) >= OLD_MS ? time : null;
  // Earlier failures do not count if it has worked since then.
  const hasFailed = value === null && errorUpdatedAt > dataUpdatedAt;
  // The same until something is fetched, so that a new reading does not draw the totals and curves.
  const part = useMemo(
    (): Part<T> => ({ value, time, asOf, hasFailed }),
    [value, time, asOf, hasFailed],
  );
  return [part, refetch] as const;
}
