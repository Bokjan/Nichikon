import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { IssuedCredential, SiteSettings } from '../api/client';

interface Issued {
  readonly id: number;
  /** `null` once it has been revoked: what cannot be used any more must not be shown as if it could. */
  readonly token: string | null;
  readonly at: number;
}

/**
 * The credential that has just been issued. Its token is only here, and gone with the screen.
 *
 * `updatedAt` is when the settings have arrived.
 */
export function useIssued({ site, credentials }: SiteSettings, updatedAt: number) {
  const queries = useQueryClient();
  const [issued, setIssued] = useState<Issued | null>(null);

  const isListed = credentials.some(({ id }) => id === issued?.id);
  if (issued?.token && updatedAt > issued.at && !isListed) setIssued({ ...issued, token: null });

  /** Keeps a new one in place of the last. */
  const keep = async ({ id, token }: IssuedCredential) => {
    // An answer that is under way does not have it yet, and would look as if it had been revoked.
    await queries.cancelQueries({ queryKey: ['settings', site.id] });
    setIssued({ id, token, at: Date.now() });
  };
  return {
    token: issued?.token ?? null,
    /** Whether it has been revoked since, here or on another device. */
    isRevoked: issued !== null && issued.token === null,
    keep,
  };
}
