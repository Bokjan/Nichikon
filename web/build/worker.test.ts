import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import { worker } from './worker.ts';

const HTML = '<head><meta charset="utf-8" /></head>';

/** What Vite has made, as far as the plugin looks at it. */
function bundleOf() {
  return {
    'assets/app-1.js': { type: 'chunk', code: 'app()', imports: [] as string[] },
    'assets/app-2.css': { type: 'asset', source: 'p {}' as string | Uint8Array },
    'index.html': { type: 'asset', source: HTML },
    'licenses.txt': { type: 'asset', source: 'MIT' },
    'sw.js': { type: 'chunk', code: 'run(self, __BUILD__)', imports: [] as string[] },
  };
}

type Bundle = ReturnType<typeof bundleOf>;

/** The version in the page, and what the worker is told. */
async function build(change = (_: Bundle) => {}) {
  const bundle = bundleOf();
  change(bundle);
  const plugin = worker();
  const { configResolved, generateBundle } = plugin as unknown as {
    configResolved: (config: { publicDir: string }) => void;
    generateBundle: { handler: (options: null, bundle: Bundle) => Promise<void> };
  };
  configResolved({ publicDir: 'public' });
  const error = (text: string) => {
    throw new Error(text);
  };
  await generateBundle.handler.call({ error }, null, bundle);
  const version = /<meta name="version" content="(.+)" \/>/.exec(bundle['index.html'].source)?.[1];
  const told = JSON.parse(/run\(self, (.*)\)/.exec(bundle['sw.js'].code)?.[1] ?? '');
  return { version, told };
}

const hash = (content: string | Uint8Array) =>
  `sha256-${createHash('sha256').update(content).digest('base64')}`;

it('tells the worker which files there are and what is in them', async () => {
  const { version, told } = await build();
  expect(version).toMatch(/^[0-9a-f]{16}$/);
  expect(told).toEqual({
    version,
    files: {
      '/assets/app-1.js': hash('app()'),
      '/assets/app-2.css': hash('p {}'),
      '/icon.svg': hash(readFileSync('public/icon.svg')),
      '/icon-tab.svg': hash(readFileSync('public/icon-tab.svg')),
    },
  });
});

it.each<[string, (bundle: Bundle) => void]>([
  ['a script', (bundle) => (bundle['assets/app-1.js'].code = 'other()')],
  ['a style sheet', (bundle) => (bundle['assets/app-2.css'].source = 'q {}')],
  ['the page', (bundle) => (bundle['index.html'].source = `${HTML}<p>`)],
  ['the worker', (bundle) => (bundle['sw.js'].code = 'other(); run(self, __BUILD__)')],
])('is another version with another content of %s', async (_, change) => {
  expect((await build(change)).version).not.toBe((await build()).version);
});

it('refuses a worker that needs other files', async () => {
  const change = (bundle: Bundle) => void bundle['sw.js'].imports.push('assets/app-1.js');
  await expect(build(change)).rejects.toThrow('shares code');
});
