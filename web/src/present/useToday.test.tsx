import { QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { expect, it } from 'vitest';
import { SessionContext } from '../session/context';
import { Session } from '../session/session';
import { FakeServer, HOME } from '../test/server';
import { useToday } from './useToday';

it('returns the same as long as nothing changes', async () => {
  const server = new FakeServer();
  server.user = 'alice';
  const minute = Math.floor(Date.now() / 60_000) * 60_000;
  const session = new Session({ username: 'alice', is_admin: false }, () => {});
  const wrapper = ({ children }: { children: ReactNode }) => (
    <SessionContext value={session}>
      <QueryClientProvider client={session.queries}>{children}</QueryClientProvider>
    </SessionContext>
  );
  const { result, rerender } = renderHook(() => useToday(HOME, true, minute), { wrapper });
  await waitFor(() => {
    expect(result.current.power.value).not.toBeNull();
    expect(result.current.energy.value).not.toBeNull();
  });
  const before = result.current;
  rerender();
  expect(result.current.power).toBe(before.power);
  expect(result.current.energy).toBe(before.energy);
});
