import { execFileSync } from 'node:child_process';
import { expect, it } from 'vitest';
import { collectorCommand } from './command.ts';

// Those that people have. `cargo` is replaced by a function that says what it gets.
it.each(['bash', 'zsh'])('is understood by %s', (shell) => {
  try {
    execFileSync(shell, ['-c', 'true']);
  } catch {
    return; // Not on this computer.
  }
  const stub = `cargo() { printf '[%s]' "$@"; printf '{%s}' "$COLLECTOR_TOKEN"; }; HOME='/a b'; `;
  const command = collectorCommand('http://[::1]:8080', 3);
  const output = execFileSync(
    shell,
    ['-c', `${stub}${command}; printf '<%s>' "$COLLECTOR_TOKEN"`],
    {
      input: 'nck_made-up\\n$x\n',
      encoding: 'utf8',
    },
  );
  expect(output).toBe(
    '認証情報: \n[run][--release][-p][nichikon-collector][--][--server-url][http://[::1]:8080]' +
      '[--data-dir][/a b/nichikon-collector/3]{nck_made-up\\n$x}<>',
  );
});
