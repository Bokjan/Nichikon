import type { Periods } from '../api/client';
import type { Lane, LaneItem, Mark } from '../charts/markTypes';
import { limitsOf } from '../energy/power';
import { modeName, modeText } from '../energy/streams';
import { dateIn, formatMinute } from '../format';
import { momentText, shortMomentText } from './notes';
import type { Period } from './period';
import { namesOf, type Row } from './rows';

type Event = Periods['periods'][number];

const MINUTE_MS = 60_000;

/** Something that lasted for some time. In milliseconds. */
interface Time {
  readonly start: number;
  readonly end: number;
}

export interface Events {
  readonly missing: readonly Time[];
  readonly restraint: readonly Time[];
  readonly faults: readonly (Time & { readonly code: number | null })[];
  /**
   * Each one up to the next. Where nothing was measured in between, nobody knows when the mode was changed. It
   * is shown where another one was found.
   */
  readonly modes: readonly (Time & { readonly mode: Event['mode'] })[];
}

export function eventsOf({ periods }: Pick<Periods, 'periods'>): Events {
  const of = (kind: Event['kind']) =>
    periods
      .filter((event) => event.kind === kind)
      .map((event) => ({ ...event, ...limitsOf(event) }));
  const modes: { start: number; end: number; mode: Event['mode'] }[] = [];
  for (const { start, end, mode } of of('mode')) {
    const last = modes.at(-1);
    if (last) last.end = last.mode === mode ? end : start;
    if (last?.mode !== mode) modes.push({ start, end, mode });
  }
  return { missing: of('missing'), restraint: of('restraint'), faults: of('fault'), modes };
}

export const NO_EVENTS: Events = { missing: [], restraint: [], faults: [], modes: [] };

/** Green is how it is nearly always. Only something else is marked. */
const unusual = ({ modes }: Events) => modes.filter(({ mode }) => mode !== 'green');
const hasModes = (events: Events) => unusual(events).length > 0;

/** The names of the rows, which are short enough for the room beside the charts. */
const LANES = { mode: 'モード', restraint: '抑制', fault: '異常' };

/** What lies behind the curves and below them, in minutes since the start of the axis. */
export function onTimeAxis(events: Events, start: number): { marks: Mark[]; lanes: Lane[] } {
  const spanOf = (time: Time) => ({
    from: (time.start - start) / MINUTE_MS,
    to: (time.end - start) / MINUTE_MS,
  });
  const { missing, restraint, faults } = events;
  const modes = hasModes(events) ? events.modes : [];
  return {
    marks: [
      ...missing.map((time): Mark => ({ look: 'missing', ...spanOf(time) })),
      ...restraint.map((time): Mark => ({ look: 'tint', isInFirst: true, ...spanOf(time) })),
      ...faults.map((time): Mark => ({ look: 'tint', ...spanOf(time) })),
      ...modes.slice(1).map((time): Mark => {
        const { from } = spanOf(time);
        return { look: 'change', from, to: from };
      }),
    ],
    lanes: lanesOf(
      unusual(events).map((time) => ({
        ...{ look: 'part', text: modeName(time.mode), ...spanOf(time) },
      })),
      restraint.map((time) => ({ look: 'low', ...spanOf(time) })),
      faults.map((time) => ({ look: 'high', ...spanOf(time) })),
    ),
  };
}

/** Only those with something in them. */
function lanesOf(modes: LaneItem[], restraint: LaneItem[], faults: LaneItem[]): Lane[] {
  return [
    { name: LANES.mode, items: modes },
    { name: LANES.restraint, items: restraint },
    { name: LANES.fault, items: faults },
  ].filter(({ items }) => items.length > 0);
}

/**
 * The same below bars, of which each has one place on the axis. When the output was restrained and when there was
 * a fault is known for each bar, and marked for all of it: a minute of a month could not be found again.
 */
export function onBarAxis(events: Events, rows: readonly Row[]): Lane[] {
  const placeOf = (time: number) => {
    const index = rows.findIndex(({ item }) => time < limitsOf(item).end);
    const row = rows[index];
    if (!row) return rows.length;
    const { start, end } = limitsOf(row.item);
    return index + Math.max((time - start) / (end - start), 0);
  };
  const blocks = (look: 'low' | 'high', of: (row: Row) => number): LaneItem[] =>
    rows.flatMap((row, index) =>
      of(row) > 0 ? [{ look, from: index + EDGE, to: index + 1 - EDGE }] : [],
    );
  return lanesOf(
    unusual(events).map(({ start, end, mode }) => ({
      ...{ look: 'part', text: modeName(mode) },
      ...{ from: placeOf(start), to: placeOf(end) },
    })),
    blocks('low', ({ item }) => item.restrained),
    blocks('high', ({ item }) => item.faulty),
  );
}

/** Beside a block, so that each day has its own. In places. */
const EDGE = 0.15;

const isWithin = (time: Time, { start, end }: Time) => time.start < end && time.end > start;

/** What was different from usual at some time, in words. */
export function wordsAt(events: Events, time: Time): string[] {
  const of = <T extends Time>(some: readonly T[]) => some.filter((one) => isWithin(one, time));
  const words = hasModes(events) ? of(events.modes).map(({ mode }) => modeText(mode)) : [];
  return [
    ...(of(events.missing).length > 0 ? ['測定が途切れた時間'] : []),
    ...(words.length > 0 ? [`モード：${words.join(' → ')}`] : []),
    ...(of(events.restraint).length > 0 ? ['出力抑制'] : []),
    ...new Set(of(events.faults).map(({ code }) => `異常${codeText(code)}`)),
  ];
}

/** The meaning of the numbers is not public. */
const codeText = (code: number | null) => (code === null ? '' : `（コード ${code}）`);

/** So many changes of the mode are said one by one. */
const MOST_CHANGES = 3;

/** What was different from usual within a bar, in words. `period` is that of all bars. */
export function wordsOf(events: Events, { item }: Row, period: Period, timeZone: string): string[] {
  const { start, end } = limitsOf(item);
  const { restrained, faulty, fault_code } = item;
  const changes = events.modes
    .slice(1)
    .filter((change) => start <= change.start && change.start < end);
  const when = (time: number) =>
    period.kind === 'month' ? formatMinute(time, timeZone) : momentText(time, timeZone, period);
  return [
    ...(changes.length > MOST_CHANGES
      ? [`モードの切り替え：${changes.length} 回`]
      : changes.map(({ start, mode }) => `${when(start)} から${modeText(mode)}`)),
    ...(restrained > 0 ? [`出力抑制：${durationText(restrained)}`] : []),
    ...(faulty > 0 ? [`異常：${durationText(faulty)}${codeText(fault_code)}`] : []),
  ];
}

/** 「1 時間 35 分」 */
export function durationText(minutes: number): string {
  const [hours, rest] = [Math.floor(minutes / 60), Math.round(minutes % 60)];
  return [hours > 0 && `${hours} 時間`, (rest > 0 || hours === 0) && `${rest} 分`]
    .filter(Boolean)
    .join(' ');
}

/** So many times are said one by one. */
const MOST_TIMES = 3;

/** What the marks below and behind the curves are about, for everybody to read. */
export function notesOnTime(events: Events, period: Period, timeZone: string): string[] {
  const { restraint, faults } = events;
  const text = ({ start, end }: Time) => {
    const [first, last, next] = [start, end - 1, end].map((time) => dateIn(time, timeZone));
    const from = shortMomentText(start, timeZone, period);
    if (first !== last) return `${from}～${shortMomentText(end, timeZone, period)}`;
    // Midnight is of the next day.
    return `${from}～${next === last ? formatMinute(end, timeZone) : '24:00'}`;
  };
  const minutes = restraint.reduce((sum, { start, end }) => sum + (end - start) / MINUTE_MS, 0);
  const list = (name: string, times: readonly string[]) => {
    const others = times.length - MOST_TIMES;
    const first = times.slice(0, MOST_TIMES).join('、');
    return times.length === 0
      ? []
      : [`${name}：${first}${others > 0 ? `、ほか ${others} 件` : ''}`];
  };
  return [
    ...list(
      UNUSUAL,
      unusual(events).map((one) => `${modeText(one.mode)} ${text(one)}`),
    ),
    ...list(
      '異常',
      faults.map((one) => `${text(one)}${codeText(one.code)}`),
    ),
    ...(restraint.length > 0 ? [`出力抑制：合計 ${durationText(minutes)}`] : []),
  ];
}

const UNUSUAL = 'グリーンモード以外';

/** The same for bars, by their names. */
export function notesOnBars(
  events: Events,
  rows: readonly Row[],
  unit: 'day' | 'month' | 'year',
): string[] {
  const byMode = new Map<string, Time[]>();
  for (const { start, end, mode } of unusual(events)) {
    const name = modeText(mode) ?? '';
    byMode.set(name, [...(byMode.get(name) ?? []), { start, end }]);
  }
  const modes = [...byMode].map(([name, times]) => {
    const isMeant = ({ item }: Row) => times.some((time) => isWithin(time, limitsOf(item)));
    return `${name}（${namesOf(rows, unit, isMeant)}）`;
  });
  const faulty = rows.filter(({ item }) => item.faulty > 0);
  const codes = [...new Set(faulty.map(({ item }) => item.fault_code))].filter(
    (code) => code !== null,
  );
  const restrained = namesOf(rows, unit, ({ item }) => item.restrained > 0);
  return [
    ...(modes.length > 0 ? [`${UNUSUAL}：${modes.join('、')}`] : []),
    ...(faulty.length > 0
      ? [
          `異常：${namesOf(rows, unit, ({ item }) => item.faulty > 0)}${
            codes.length > 0 ? `（コード ${codes.join('、')}）` : ''
          }`,
        ]
      : []),
    ...(restrained ? [`出力抑制：${restrained}`] : []),
  ];
}
