import { spawnSync } from 'node:child_process';
import { describe, expect, it } from 'vitest';
import { collectorCommand } from './command.ts';

// Without the files with which people set up their shell. What is in them must not decide about this test.
const SHELLS: Record<string, string[]> = { bash: ['--noprofile', '--norc'], zsh: ['-f'] };
const env = { PATH: process.env.PATH ?? '', HOME: '/a b' };

/** Those that people have. If one is not on this computer, the test is listed as skipped. */
describe.each(Object.entries(SHELLS))('%s', (shell, options) => {
  const isMissing = spawnSync(shell, [...options, '-c', 'true'], { env }).error !== undefined;

  it.skipIf(isMissing)('understands the command', () => {
    // `cargo` is replaced by a function that says what it gets.
    const stub = `cargo() { printf '[%s]' "$@"; printf '{%s}' "$COLLECTOR_TOKEN"; }; `;
    const command = collectorCommand('http://[::1]:8080', 3);
    const script = `${stub}${command}; printf '<%s>' "$COLLECTOR_TOKEN"`;
    const { stdout, stderr } = spawnSync(shell, [...options, '-c', script], {
      env,
      input: 'nck_made-up\\n$x\n',
      encoding: 'utf8',
    });
    expect(stderr).toBe('');
    expect(stdout).toBe(
      '認証情報: \n[run][--release][-p][nichikon-collector][--][--server-url][http://[::1]:8080]' +
        '[--data-dir][/a b/nichikon-collector/3]{nck_made-up\\n$x}<>',
    );
  });
});
