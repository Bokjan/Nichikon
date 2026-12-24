import { expect, it } from 'vitest';
import { TROUBLES } from './trouble';

const programs = import.meta.glob<string>(
  [
    '../../../crates/collector/src/**/*.rs',
    '!../../../crates/collector/src/**/tests.rs',
    '../../../scripts/install.{sh,ps1}',
  ],
  { query: '?raw', import: 'default', eager: true },
);

it('explains only what the programs really say', () => {
  expect(Object.keys(programs).length).toBeGreaterThan(15);
  // Long texts go on in the next line.
  const text = Object.values(programs)
    .map((source) => source.replace(/\\\n\s*/g, ''))
    .join('\n');
  for (const { said } of TROUBLES) {
    // These are of the shell and of the command before our script.
    if (!/^(curl|irm|Invoke-RestMethod)\b/.test(said)) expect(text, said).toContain(said);
  }
  for (const said of [
    'Connected.',
    'Credential (',
    'addresses =',
    '--delete-data',
    '--device-ip',
  ]) {
    expect(text, said).toContain(said);
  }
});
