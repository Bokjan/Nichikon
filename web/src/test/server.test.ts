import { expect, it } from 'vitest';
import { FakeServer, HOME } from './server';

it('answers what it knows, and fails for anything else', async () => {
  const server = new FakeServer();
  server.user = 'alice';
  expect(await (await fetch('/api/v1/sites/1/current', {})).json()).toMatchObject({ site: HOME });
  expect((await fetch('/api/v1/sites/99/current', {})).status).toBe(404);
  expect(FakeServer.unknown).toEqual([]);

  const unknown = ['/api/v1/sites/1/costs', '/api/v1/sites/1/current/costs', '/api/v1/costs'];
  for (const path of unknown) await expect(fetch(path, {}), path).rejects.toThrow(path);
  await expect(fetch('/api/v1/sites/1/current', { method: 'PUT' })).rejects.toThrow('PUT');
  // Otherwise, this test would fail as well.
  expect(FakeServer.unknown.splice(0)).toEqual([
    ...unknown.map((path) => `GET ${path}`),
    'PUT /api/v1/sites/1/current',
  ]);
});
