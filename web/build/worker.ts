import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import type { Plugin } from 'vite';

const PAGE = 'index.html';
const WORKER = 'sw.js';
/** Of the files in `public/`, those that the page itself and its tab show. */
const PUBLIC = ['icon.svg', 'icon-tab.svg'];

/**
 * Tells the service worker (`src/worker/`) which files to store and what is in them, and gives the build a
 * version.
 *
 * The version stands in the page, from where the server reads it as well, to tell pages that are open for a
 * long time that there is a new one. It changes whenever a file or the worker does.
 */
export function worker(): Plugin {
  let directory = '';
  return {
    name: 'nichikon:worker',
    apply: 'build',
    enforce: 'post',
    config: () => ({
      build: {
        rolldownOptions: {
          input: { index: PAGE, sw: 'src/worker/sw.ts' },
          output: {
            // Browsers look for a new worker at the same address.
            entryFileNames: ({ name }) => (name === 'sw' ? WORKER : 'assets/[name]-[hash].js'),
          },
        },
      },
    }),
    configResolved(config) {
      directory = config.publicDir;
    },
    generateBundle: {
      order: 'post',
      async handler(_, bundle) {
        const page = bundle[PAGE];
        const script = bundle[WORKER];
        if (page?.type !== 'asset' || script?.type !== 'chunk')
          this.error('page or worker missing');
        // Browsers run it as a classic script.
        if (script.imports.length > 0) this.error('the worker shares code with the page');
        const files: Record<string, string> = {};
        const add = (name: string, content: string | Uint8Array) => {
          files[`/${name}`] = `sha256-${createHash('sha256').update(content).digest('base64')}`;
        };
        for (const name of Object.keys(bundle).sort()) {
          const file = bundle[name];
          if (!file || !name.startsWith('assets/')) continue;
          add(name, file.type === 'chunk' ? file.code : file.source);
        }
        for (const name of PUBLIC) add(name, await readFile(join(directory, name)));
        const hash = createHash('sha256').update(JSON.stringify(files));
        const version = hash.update(page.source).update(script.code).digest('hex').slice(0, 16);

        script.code = replace(script.code, '__BUILD__', JSON.stringify({ version, files }));
        page.source = replace(
          String(page.source),
          '<meta charset="utf-8" />',
          `<meta charset="utf-8" />\n    <meta name="version" content="${version}" />`,
        );
      },
    },
  };
}

function replace(text: string, old: string, by: string): string {
  const parts = text.split(old);
  if (parts.length !== 2) throw new Error(`expected "${old}" once`);
  return parts.join(by);
}
