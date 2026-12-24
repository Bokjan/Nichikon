import { spawnSync } from 'node:child_process';
import { describe, expect, it } from 'vitest';
import { collectorCommand, installCommand, updateCommand } from './command.ts';

// Without the files with which people set up their shell. What is in them must not decide about this test.
const SHELLS: Record<string, string[]> = { bash: ['--noprofile', '--norc'], zsh: ['-f'], sh: [] };
const env = { PATH: process.env.PATH ?? '' };

/** Those that people have. If one is not on this computer, the test is listed as skipped. */
describe.each(Object.entries(SHELLS))('%s', (shell, options) => {
  const isMissing = spawnSync(shell, [...options, '-c', 'true'], { env }).error !== undefined;

  it.skipIf(isMissing).each([
    [installCommand('linux', 'http://[::1]:8080'), '[--server-url][http://[::1]:8080]'],
    [
      installCommand('macos', 'http://192.0.2.10:8090'),
      '[--server-url][http://192.0.2.10:8090][--allow-insecure-server]',
    ],
    [updateCommand('linux'), '[]'],
  ])('understands %s', (command, expected) => {
    // `curl` is replaced by a function that gives a script which says with what it is started.
    const stub = `curl() { [ "$1 $2 $3" = "--proto =https -fsSL" ] && [ "\${4##*/}" = install.sh ] && echo 'printf "[%s]" "$@"'; }; `;
    const { stdout, stderr } = spawnSync(shell, [...options, '-c', stub + command], {
      env,
      encoding: 'utf8',
    });
    expect(stderr).toBe('');
    expect(stdout).toBe(expected);
  });

  it.skipIf(isMissing)('starts the installed program by its whole path', () => {
    const stub = `sudo() { printf '[%s]' "$@"; }; `;
    for (const [system, path] of [
      ['linux', '/usr/local/bin/nichikon-collector'],
      ['macos', '/Library/Application Support/Nichikon Collector/nichikon-collector'],
    ] as const) {
      const line = stub + collectorCommand(system, 'install --device-ip auto');
      const { stdout } = spawnSync(shell, [...options, '-c', line], { env, encoding: 'utf8' });
      expect(stdout).toBe(`[${path}][install][--device-ip][auto]`);
    }
  });
});
