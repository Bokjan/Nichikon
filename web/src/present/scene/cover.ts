import type { Weather } from '../../api/client';

/** What falls, and how much of it from 1 to 3. */
export interface Falling {
  readonly what: 'rain' | 'snow';
  readonly strength: 1 | 2 | 3;
}

/** What there is between the sky and the ground. */
export interface Cover {
  /** How much of the sky the clouds cover, in percent. */
  readonly clouds: number;
  readonly falling: Falling | null;
}

/** From here on the clouds are one grey ceiling. The guess of the server says 95 for it. */
const OVERCAST = 85;

export const isOvercast = (clouds: number) => clouds >= OVERCAST;

const STRENGTHS = { light: 1, moderate: 2, heavy: 3 } as const;

/**
 * What the picture shows of the weather. `null` if nothing is known, which is not the same as a clear sky: nobody has
 * said so then.
 */
export function coverOf(weather: Weather | null): Cover | null {
  if (!weather) return null;
  const { cloud_cover_percent: clouds, precipitation, intensity } = weather;
  if (precipitation === 'rain' || precipitation === 'snow') {
    const falling = { what: precipitation, strength: STRENGTHS[intensity ?? 'light'] };
    // It can rain from a few clouds, but would seem to come from nowhere.
    return { clouds: Math.max(clouds ?? 0, OVERCAST), falling };
  }
  return clouds === null ? null : { clouds, falling: null };
}
