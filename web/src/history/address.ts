import { useCallback } from 'react';
import { useLocation } from 'react-router';
import type { Site } from '../api/client';
import { compareSearch, readCompare } from './compare';
import { addressOf, type Choice } from './period';

/**
 * Makes addresses of the history of a home that keep the comparison that was chosen, on the way to other
 * periods and to other kinds of them.
 */
export function useAddress(site: Site) {
  const { search } = useLocation();
  const kept = readCompare(search);
  return useCallback(
    (choice: Choice) => addressOf(site.id, choice) + compareSearch(kept),
    [site.id, kept],
  );
}
