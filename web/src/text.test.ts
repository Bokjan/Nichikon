// biome-ignore-all lint/suspicious/noTemplateCurlyInString: these are examples of code
import ts from 'typescript';
import { expect, it } from 'vitest';

const sources = import.meta.glob<string>(
  ['./**/*.{ts,tsx}', '!./**/*.test.{ts,tsx}', '!./test/**', '!./api/schema.d.ts'],
  { query: '?raw', import: 'default', eager: true },
);

/** Stands for a value that is inserted. */
const VALUE = '\u0001';
/** Stands for an element. */
const ELEMENT = '\u0002';

const JAPANESE = '\\p{sc=Hira}\\p{sc=Kana}\\p{sc=Han}';
const LOOSE = [
  // 「1 分」, `${count} 件`, `{time} 時点`, `${text} kWh`
  new RegExp(`[\\d${VALUE}] +(?:[${JAPANESE}]|kW|%|pt)`, 'u'),
  // <b>1</b><span> 分</span>. Not kW, kWh and % in an element of their own: beside a large number they go
  // below it if there is no room, which their style sheets decide.
  new RegExp(`^ +[${JAPANESE}]`, 'u'),
  // 「0時」, `${month}月`
  new RegExp(`\\d[${JAPANESE}]|${VALUE}[年月日時分秒]`, 'u'),
];

/** The texts of a program, as they are shown. Comments are not among them. */
function* textsOf(name: string, source: string): Generator<{ text: string; line: number }> {
  const file = ts.createSourceFile(name, source, ts.ScriptTarget.Latest, true);
  const nodes: ts.Node[] = [file];
  for (let node = nodes.pop(); node; node = nodes.pop()) {
    ts.forEachChild(node, (child) => void nodes.push(child));
    const line = file.getLineAndCharacterOfPosition(node.getStart()).line + 1;
    if (ts.isStringLiteralLike(node)) yield { text: node.text, line };
    if (ts.isTemplateExpression(node)) {
      const rest = node.templateSpans.map((span) => VALUE + span.literal.text);
      yield { text: node.head.text + rest.join(''), line };
    }
    if (ts.isJsxElement(node) || ts.isJsxFragment(node)) {
      yield { text: node.children.map(childText).join(''), line };
    }
  }
}

function childText(child: ts.JsxChild): string {
  if (ts.isJsxExpression(child)) {
    const { expression } = child;
    if (!expression) return '';
    return ts.isStringLiteralLike(expression) ? expression.text : VALUE;
  }
  if (!ts.isJsxText(child)) return ELEMENT;
  // Lines are joined with a space, and the space around the first and the last one goes.
  const lines = child.text.split('\n');
  return lines
    .map((line, index) => {
      const start = index === 0 ? line : line.trimStart();
      return index === lines.length - 1 ? start : start.trimEnd();
    })
    .filter(Boolean)
    .join(' ');
}

function looseIn(name: string, source: string): string[] {
  return [...textsOf(name, source)]
    .filter(({ text }) => LOOSE.some((pattern) => pattern.test(text)))
    .map(({ text, line }) => `${name}:${line} ${text.replaceAll(VALUE, '…')}`);
}

it('keeps numbers and their units on one line', () => {
  expect(Object.keys(sources).length).toBeGreaterThan(50);
  expect(Object.entries(sources).flatMap(([name, source]) => looseIn(name, source))).toEqual([]);
});

it.each([
  "'ふつうは 1 分ほど'",
  '`あと ${count} 種類`',
  '`${month}月`',
  "'0時～'",
  '`最大 ${power} kW`',
  '<p>1 日の区切り</p>',
  '<p>{time} 時点</p>',
  "<p>{time}{' '}から</p>",
  '<p>\n  あと 1\n  分\n</p>',
  '<p>{time}<span> 時点</span></p>',
])('finds %s', (source) => {
  expect(looseIn('example.tsx', `x = ${source};`)).toHaveLength(1);
});

it.each([
  '// ふつうは 1 分ほど',
  '/** 「1 時間 35 分」, 12月24日 */',
  "withUnit(1, '分')",
  "'1\\u00a0分'",
  '<p>あと 1&nbsp;分</p>',
  "<p>あと {withUnit(1, '分')}待つ</p>",
  "'番号 1、残量 5'",
  '<p>{number}<span> kW</span></p>',
  '`${name}の設定`',
])('lets %s pass', (source) => {
  expect(looseIn('example.tsx', `${source}\n`)).toEqual([]);
});
