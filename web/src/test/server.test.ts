import { expect, it } from 'vitest';
import { FakeServer, HOME } from './server';
import { unknown } from './unknown';

it('answers what it knows, and fails for anything else', async () => {
  const server = new FakeServer();
  server.user = 'alice';
  expect(await (await fetch('/api/v1/sites/1/current', {})).json()).toMatchObject({ site: HOME });
  expect((await fetch('/api/v1/sites/99/current', {})).status).toBe(404);
  expect(unknown).toEqual([]);

  const paths = ['/api/v1/sites/1/costs', '/api/v1/sites/1/current/costs', '/api/v1/costs'];
  for (const path of paths) await expect(fetch(path, {}), path).rejects.toThrow(path);
  await expect(fetch('/api/v1/sites/1/current', { method: 'PUT' })).rejects.toThrow('PUT');
  // Otherwise, this test would fail as well.
  expect(unknown.splice(0)).toEqual([
    ...paths.map((path) => `GET ${path}`),
    'PUT /api/v1/sites/1/current',
  ]);
});
