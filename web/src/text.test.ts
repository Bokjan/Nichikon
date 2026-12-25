// biome-ignore-all lint/suspicious/noTemplateCurlyInString: these are examples of code
import ts from 'typescript';
import { expect, it } from 'vitest';
import index from '../index.html?raw';
import manifest from '../public/manifest.webmanifest?raw';

const sources = import.meta.glob<string>(
  ['./**/*.{ts,tsx}', '!./**/*.test.{ts,tsx}', '!./test/**', '!./api/schema.d.ts'],
  { query: '?raw', import: 'default', eager: true },
);

/** Stands for a value that is inserted. */
const VALUE = '\u0001';
/** Stand for the beginning and the end of an element. */
const [OPEN, CLOSE] = ['\u0002', '\u0003'];

const JAPANESE = '\\p{sc=Hira}\\p{sc=Kana}\\p{sc=Han}ー';
/** What is counted, or follows a time. */
const UNITS =
  '年|月|日|時|分|秒|週|件|人|回|台|番(?!号)|文字|種類|段階|か月|か所|ビット|ポイント|本指|ごろ';

const MISTAKES = [
  // 「約 2」, 「1 分」, `{time}&nbsp;時点`, `<b>1</b> 件`: a space of any kind. One between two elements passes, since
  // those are two things beside each other. Within a string, `sideBySide` says so.
  new RegExp(`[${JAPANESE}、。・：（「『]\\s|\\s[${JAPANESE}、。・：）」』]`, 'u'),
  // 「62 %」, `<span> %</span>`
  /\s%/,
  // `{count} <span>件</span>`
  new RegExp(`[\\d${VALUE}]${CLOSE}*\\s+${OPEN}*(?:${UNITS})`, 'u'),
  // 「0時」, `${month}月`, `<b>{count}</b>件`: a line could end there. If the unit has an element of its own, that is
  // for the style sheet to decide.
  new RegExp(`\\d${CLOSE}*[${JAPANESE}]|${VALUE}${CLOSE}*(?:${UNITS})`, 'u'),
  // `${power} kW`: the space is right, but a line could end there. The same goes for an element of its own.
  new RegExp(`[\\d${VALUE}] +(?:kW|pt)`, 'u'),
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
      const rest = node.templateSpans.map((span) => valueText(span.expression) + span.literal.text);
      yield { text: node.head.text + rest.join(''), line };
    }
    if (ts.isJsxElement(node) || ts.isJsxFragment(node)) yield { text: textIn(node), line };
  }
}

function valueText(expression: ts.Expression): string {
  if (ts.isStringLiteralLike(expression)) return expression.text;
  const name = ts.isIdentifier(expression) ? expression.text : '';
  return name === 'SPACE' ? '\u00a0' : name === 'JOINER' ? '\u2060' : VALUE;
}

const textIn = ({ children }: ts.JsxElement | ts.JsxFragment): string =>
  children.map(childText).join('');

function childText(child: ts.JsxChild): string {
  if (ts.isJsxExpression(child)) return child.expression ? valueText(child.expression) : '';
  if (ts.isJsxSelfClosingElement(child)) return OPEN + CLOSE;
  if (!ts.isJsxText(child)) return OPEN + textIn(child) + CLOSE;
  // Lines are joined with a space, and the space around the first and the last one goes.
  const lines = child.text.replace(/&(?:\w+sp|#\w+);/g, '\u00a0').split('\n');
  return lines
    .map((line, index) => {
      const start = index === 0 ? line : line.replace(/^[ \t]+/, '');
      return index === lines.length - 1 ? start : start.replace(/[ \t]+$/, '');
    })
    .filter(Boolean)
    .join(' ');
}

const isWrong = (text: string) => MISTAKES.some((pattern) => pattern.test(text));

function mistakesIn(name: string, source: string): string[] {
  return [...textsOf(name, source)]
    .filter(({ text }) => isWrong(text))
    .map(({ text, line }) => `${name}:${line} ${text.replaceAll(VALUE, '…')}`);
}

it('has no space beside Japanese characters, and keeps numbers and their units on one line', () => {
  expect(Object.keys(sources).length).toBeGreaterThan(50);
  expect(Object.entries(sources).flatMap(([name, source]) => mistakesIn(name, source))).toEqual([]);
});

it('has none in what is shown without the program, and in the description of the app', () => {
  const page = new DOMParser().parseFromString(index, 'text/html');
  const texts = [...page.querySelectorAll('title, p, noscript')].map((one) =>
    (one.textContent ?? '').trim(),
  );
  expect(texts).toHaveLength(3);
  const { name, short_name, description } = JSON.parse(manifest);
  expect([...texts, name, short_name, description].filter(isWrong)).toEqual([]);
});

it.each([
  "'ふつうは 1\u2060分ほど'",
  "'1 分ほど'",
  "'1\\u00a0分'",
  "'1\\u2009分'",
  "'1\u3000分'",
  "'Safari で開く'",
  "'ブラウザの JavaScript'",
  "'測定中 です'",
  "'残量は 62%'",
  "'62 %'",
  "'62\\u00a0%'",
  "'1%\\u00a0未満'",
  "'0時～'",
  '`あと ${count}`',
  '`${count} 種類`',
  '`${count}種類`',
  '`${count}${SPACE}件`',
  '`${month}月`',
  '`最大${power} kW`',
  '<p>1日の区切り</p>',
  '<p>{time} 時点</p>',
  '<p>{time}&nbsp;時点</p>',
  '<p>{time}&#8239;時点</p>',
  "<p>{time}{' '}から</p>",
  '<p>\n  機器のIP\n  アドレス\n</p>',
  "<p>\n  最長{' '}\n  {time}\n</p>",
  '<p><b>1</b> 件</p>',
  '<p><b>{count}</b> 件</p>',
  '<p><b>{count}</b>件</p>',
  '<p>{count} <span>件</span></p>',
  '<p>{time}<span> 時点</span></p>',
  '<p>{percent}<span> %</span></p>',
  '<p><span>残量 </span><span>{percent}</span></p>',
  '<p>最後に <code>auto</code></p>',
  '<p><code>auto</code> と入力します</p>',
  '<Fact label="残量 62%" />',
])('finds %s', (source) => {
  expect(mistakesIn('example.tsx', `x = ${source};`)).not.toEqual([]);
});

it.each([
  '// ふつうは 1 分ほど',
  '/** 「1 時間 35 分」, 12月24日 */',
  "withUnit(1, '分')",
  "sideBySide('昨日', time)",
  '`${date} ${time}`',
  '`${name}の設定`',
  "'1\\u2060分'",
  "'5.2\\u00a0kWhのうち'",
  "'番号1、残量5'",
  "'Raspberry Piも'",
  "<p>あと{withUnit(1, '分')}待つ</p>",
  "<p>\n  あと\n  {withUnit(1, '分')}\n  待つ\n</p>",
  '<p>{number}<span> kW</span></p>',
  '<p>{day}<span>日</span></p>',
  "<p><span>残量</span>{' '}<span>{percent}</span></p>",
  '<p>{name} <span>番号{id}</span></p>',
])('lets %s pass', (source) => {
  expect(mistakesIn('example.tsx', `${source}\n`)).toEqual([]);
});
