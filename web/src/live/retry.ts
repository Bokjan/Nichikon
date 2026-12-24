const FIRST_MS = 1000;
const LONGEST_MS = 30_000;

/**
 * Time to wait before the next attempt, after `failures` attempts in a row have failed.
 *
 * It doubles up to half a minute. A quarter of it is random, so that not all browsers come at the
 * same moment after the server has been restarted.
 */
export function retryDelay(failures: number, random: () => number = Math.random): number {
  const longest = Math.min(FIRST_MS * 2 ** failures, LONGEST_MS);
  return longest * (0.75 + 0.25 * random());
}
