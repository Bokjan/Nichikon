import type { Site } from '../api/client';

const KEY = 'nichikon.site';

/** The site with the number in the address. `01` is not a way to write 1. */
export function findSite(sites: readonly Site[], id: string | undefined): Site | undefined {
  return sites.find((site) => String(site.id) === id);
}

/** Two people can have given their homes the same name. */
export const isAmbiguous = ({ id, name }: Site, sites: readonly Site[]) =>
  sites.some((other) => other.id !== id && other.name === name);

/** The site to begin with: the one used last on this device if the user may see it. */
export function firstSite(sites: readonly Site[]): Site | undefined {
  return findSite(sites, readLast()) ?? sites[0];
}

/** Only the number is kept, which says nothing to the next user of this browser. */
export function rememberSite(site: Site): void {
  try {
    localStorage.setItem(KEY, String(site.id));
  } catch {
    // Forbidden or full. Then it begins with the first one.
  }
}

function readLast(): string | undefined {
  try {
    return localStorage.getItem(KEY) ?? undefined;
  } catch {
    return undefined;
  }
}
