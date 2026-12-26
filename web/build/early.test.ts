import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import { early } from './early.ts';

const SOURCE = readFileSync('src/early.js', 'utf8');

interface Tag {
  tag: string;
  attrs: { src: string; type?: string; defer?: boolean; async?: boolean };
  injectTo: string;
}

/** What is put into the page, and the files that are added. */
function run(command: 'build' | 'serve') {
  const { configResolved, transformIndexHtml, generateBundle } = early() as unknown as {
    configResolved: (config: { command: string }) => void;
    transformIndexHtml: { handler: () => Tag[] };
    generateBundle: () => void;
  };
  configResolved({ command });
  const files: { fileName: string; source: string }[] = [];
  generateBundle.call({ emitFile: (file: (typeof files)[number]) => files.push(file) });
  return { tags: transformIndexHtml.handler(), files };
}

it('puts the script into the head, as a file with a hash that runs before anything is painted', () => {
  const { tags, files } = run('build');
  const hash = createHash('sha256').update(SOURCE).digest('hex').slice(0, 8);
  expect(files).toEqual([{ type: 'asset', fileName: `assets/early-${hash}.js`, source: SOURCE }]);
  // Neither a module nor `defer` or `async`, all of which would come too late.
  expect(tags).toEqual([
    { tag: 'script', attrs: { src: `/assets/early-${hash}.js` }, injectTo: 'head' },
  ]);
  expect(run('serve').tags[0]?.attrs.src).toBe('/src/early.js');
});

it('is a part of the build', () => {
  // Read and not run, because the configuration only works within Vite.
  expect(readFileSync('vite.config.ts', 'utf8')).toMatch(/plugins: \[[^\]]*\bearly\(\)/);
});
