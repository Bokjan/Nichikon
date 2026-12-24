import { expect, it } from 'vitest';
import { collectorCommand, isLoopback, isOpenHttp } from './command';

it('allows plain http only where the collector would refuse it', () => {
  for (const [origin, loopback, open] of [
    ['https://battery.example', false, false],
    ['https://battery.example:8443', false, false],
    ['http://127.0.0.1:8080', true, false],
    ['http://127.1.2.3', true, false],
    ['http://localhost:5173', true, false],
    ['http://[::1]:8080', true, false],
    ['http://192.0.2.10:8090', false, true],
    ['http://localhost.example', false, true],
    ['http://127.0.0.1.example', false, true],
  ] as const) {
    expect([isLoopback(origin), isOpenHttp(origin)], origin).toEqual([loopback, open]);
    expect(collectorCommand(origin, 1).includes('--allow-insecure-server'), origin).toBe(open);
  }
});

it('is one line without the credential', () => {
  const command = collectorCommand('https://battery.example', 3);
  expect(command).not.toContain('\n');
  expect(command).toContain('read -rs COLLECTOR_TOKEN');
});
