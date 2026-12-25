import type { Credential } from '../api/client';

/** How one speaks of the connection of a collector, on every screen. */
export const CONNECTIONS: Record<Credential['connection'], string> = {
  online: '接続中',
  connecting: '接続待ち',
  offline: '未接続',
};
