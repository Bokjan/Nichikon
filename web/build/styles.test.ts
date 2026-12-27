import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { expect, it } from 'vitest';

const SOURCES = join(import.meta.dirname, '../src');

/** The classes in the selectors of a style sheet. */
function classesOf(css: string): Set<string> {
  const text = css.replace(/\/\*[\s\S]*?\*\/|"[^"]*"/g, '');
  // Of what is before a brace only, so that `0.5rem` in a value is none. Conditions have such values as well.
  const selectors = [...text.matchAll(/([^{};]+)\{/g)]
    .map(([, selector = '']) => selector.trim())
    .filter((selector) => !selector.startsWith('@'));
  return new Set(selectors.flatMap((one) => one.match(/(?<=\.)[a-z][\w-]*/gi) ?? []));
}

// A wrong name is only `undefined` in the program, and an element without its style is easily overlooked.
it('has every class that is used, and none that is not', () => {
  const files = readdirSync(SOURCES, { recursive: true, encoding: 'utf8' });
  const read = (file: string) => readFileSync(join(SOURCES, file), 'utf8');
  const classes = new Map(
    files
      .filter((file) => file.endsWith('.module.css'))
      .map((file) => [file, classesOf(read(file))]),
  );
  const unused = new Set(
    [...classes].flatMap(([file, all]) => [...all].map((one) => `${file} .${one}`)),
  );
  const missing: string[] = [];
  for (const file of files.filter((file) => /(?<!\.test)\.tsx?$/.test(file))) {
    const source = read(file);
    for (const [, name, target = ''] of source.matchAll(
      /import (\w+) from '([^']+\.module\.css)'/g,
    )) {
      const sheet = join(dirname(file), target);
      const known = classes.get(sheet) ?? new Set();
      const uses = new RegExp(`(?<![\\w.'/])${name}(?:\\.(\\w+)|(\\[))`, 'g');
      for (const [, one = '', isLater] of source.matchAll(uses)) {
        // `styles[kind]` can mean any of them.
        if (isLater) for (const any of known) unused.delete(`${sheet} .${any}`);
        else if (known.has(one)) unused.delete(`${sheet} .${one}`);
        else missing.push(`${file}: ${name}.${one}`);
      }
    }
  }
  expect({ missing, unused: [...unused] }).toEqual({ missing: [], unused: [] });
  expect(classes.size, 'it has looked at them').toBeGreaterThan(20);
});

// Those of the screens say more about the same elements, and with equal weight the later rule wins.
it('has the shared style sheet before all others', () => {
  const main = readFileSync(join(SOURCES, 'main.tsx'), 'utf8');
  expect(main.match(/^import .*$/m)?.[0]).toBe("import './ui/ui.module.css';");
});
