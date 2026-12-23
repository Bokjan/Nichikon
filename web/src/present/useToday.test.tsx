import { QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { expect, it } from 'vitest';
import { SessionContext } from '../session/context';
import { Session } from '../session/session';
import { FakeServer, HOME } from '../test/server';
import { nextUpdate, useToday } from './useToday';

it('waits until 15 seconds after the next full minute', () => {
  const at = (time: string) =>
    new Date(nextUpdate(Date.parse(`2026-12-24T${time}Z`))).toISOString();
  expect(at('03:00:00')).toBe('2026-12-24T03:00:15.000Z');
  expect(at('03:00:14.999')).toBe('2026-12-24T03:00:15.000Z');
  expect(at('03:00:15')).toBe('2026-12-24T03:01:15.000Z');
  expect(at('23:59:59')).toBe('2026-12-25T00:00:15.000Z');
});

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
