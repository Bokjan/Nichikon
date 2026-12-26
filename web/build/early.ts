import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Plugin } from 'vite';

const SOURCE = '/src/early.js';

/**
 * Puts `src/early.js` into the head of the page. Vite only knows modules, which run after the first paint, and the
 * Content-Security-Policy does not allow a script in the page itself. With a hash in its name it is kept like all other
 * files, so it is there at once.
 */
export function early(): Plugin {
  const source = readFileSync(join(import.meta.dirname, '..', SOURCE), 'utf8');
  const hash = createHash('sha256').update(source).digest('hex').slice(0, 8);
  const name = `assets/early-${hash}.js`;
  let isBuild = false;
  return {
    name: 'nichikon:early',
    configResolved(config) {
      isBuild = config.command === 'build';
    },
    transformIndexHtml: {
      order: 'post',
      handler: () => [
        { tag: 'script', attrs: { src: isBuild ? `/${name}` : SOURCE }, injectTo: 'head' },
      ],
    },
    generateBundle() {
      this.emitFile({ type: 'asset', fileName: name, source });
    },
  };
}
