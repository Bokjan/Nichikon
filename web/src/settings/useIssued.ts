import { type QueryKey, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';

interface Issued {
  readonly id: number;
  /** `null` once it has been revoked or used up: what cannot be used any more must not be shown as if it could. */
  readonly token: string | null;
  readonly at: number;
}

/**
 * What has just been issued: a credential, or an invitation. Its token is only here, and gone with the screen.
 *
 * `listed` are all that can be used, from the query with this key, and `updatedAt` is when they have arrived.
 */
export function useIssued(
  queryKey: QueryKey,
  listed: readonly { readonly id: number }[],
  updatedAt: number,
) {
  const queries = useQueryClient();
  const [issued, setIssued] = useState<Issued | null>(null);

  const isListed = listed.some(({ id }) => id === issued?.id);
  if (issued?.token && updatedAt > issued.at && !isListed) setIssued({ ...issued, token: null });

  /** Keeps a new one in place of the last. */
  const keep = async ({ id, token }: { id: number; token: string }) => {
    // An answer that is under way does not have it yet, and would look as if it had been revoked.
    await queries.cancelQueries({ queryKey });
    setIssued({ id, token, at: Date.now() });
  };
  /** The user has revoked this one here, and is told so. It need not be said a second time. */
  const forget = (id: number) => setIssued((issued) => (issued?.id === id ? null : issued));
  return {
    token: issued?.token ?? null,
    /** Whether it has been revoked or used up since, here or on another device. */
    isRevoked: issued !== null && issued.token === null,
    keep,
    forget,
  };
}
