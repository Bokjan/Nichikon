import { readdirSync, readFileSync } from 'node:fs';
import { join, posix } from 'node:path';
import { expect, it } from 'vitest';

const SOURCES = join(import.meta.dirname, '../src');

const BELOW_ENERGY = ['api', 'charts', 'live', 'session', 'ui'];
const BELOW_HISTORY = [...BELOW_ENERGY, 'energy'];
/** What a folder may import from, besides itself. The reasons are in `docs/ui.md`, "Folders". */
const ALLOWED: Record<string, readonly string[]> = {
  ui: [],
  charts: ['ui'],
  energy: BELOW_ENERGY,
  history: BELOW_HISTORY,
  'history/details': [...BELOW_HISTORY, 'history'],
  'history/report': [...BELOW_HISTORY, 'history', 'history/details'],
};

const files = new Set(
  readdirSync(SOURCES, { recursive: true, encoding: 'utf8' }).map((file) =>
    file.replaceAll('\\', '/'),
  ),
);

/** The files that one imports, also only their types or later. */
function importsOf(file: string): string[] {
  const source = readFileSync(join(SOURCES, file), 'utf8');
  return [...source.matchAll(/(?:\bfrom|\bimport|\bimport\()\s*'(\.[^'?]*)/g)].flatMap(
    ([, path = '']) => {
      const target = posix.join(posix.dirname(file), path);
      return [target, `${target}.ts`, `${target}.tsx`].find((one) => files.has(one)) ?? [];
    },
  );
}

/**
 * The folders that a file knows, with the file that imports from them. What lies in none, such as `format.ts`,
 * counts for what it imports itself.
 */
function foldersOf(file: string, seen = new Set<string>()): { by: string; folder: string }[] {
  if (seen.has(file)) return [];
  seen.add(file);
  return importsOf(file).flatMap((target) => {
    const folder = posix.dirname(target);
    return folder === '.' ? foldersOf(target, seen) : [{ by: file, folder }];
  });
}

it.each(Object.entries(ALLOWED))('lets %s know only what is below it', (folder, allowed) => {
  const own = [...files].filter(
    (file) => posix.dirname(file) === folder && /(?<!\.test)\.tsx?$/.test(file),
  );
  const wrong = own.flatMap((file) =>
    foldersOf(file)
      .filter((other) => other.folder !== folder && !allowed.includes(other.folder))
      .map(({ by, folder: other }) =>
        by === file
          ? `${file} imports from ${other}/`
          : `${file} knows ${other}/, because ${by} imports from it`,
      ),
  );
  expect(
    [...new Set(wrong)],
    `Move what is needed to ${folder}/ or to a folder that it may know, or pass it in from outside. See "Folders" in docs/ui.md`,
  ).toEqual([]);
  expect(own.length, 'it has looked at them').toBeGreaterThan(5);
  expect(own.flatMap(importsOf).length, 'it has found what they import').toBeGreaterThan(5);
});
