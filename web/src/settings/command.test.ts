import { expect, it } from 'vitest';
import { collectorCommand, installCommand, isLoopback, isOpenHttp, updateCommand } from './command';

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
    for (const system of ['linux', 'macos', 'windows'] as const) {
      const command = installCommand(system, origin);
      expect(command.includes(' --allow-insecure-server'), origin).toBe(open);
      expect(command).toContain(` --server-url '${origin}'`);
      expect(command).not.toContain('\n');
    }
  }
});

it('updates without settings, so that those of the installation stay', () => {
  for (const system of ['linux', 'macos', 'windows'] as const) {
    expect(updateCommand(system)).toMatch(/(\| sh|\)\)\))$/);
  }
});

it('names the installed program by its whole path', () => {
  const uninstall = (system: 'linux' | 'macos' | 'windows') =>
    collectorCommand(system, 'uninstall');
  expect(uninstall('linux')).toBe('sudo /usr/local/bin/nichikon-collector uninstall');
  expect(uninstall('macos')).toBe(
    "sudo '/Library/Application Support/Nichikon Collector/nichikon-collector' uninstall",
  );
  expect(uninstall('windows')).toBe(
    '& "$env:ProgramFiles\\Nichikon Collector\\nichikon-collector.exe" uninstall',
  );
});
