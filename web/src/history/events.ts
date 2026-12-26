import type { EnergyItem, Periods } from '../api/client';
import type { Lane, LaneItem, Mark } from '../charts/markTypes';
import { limitsOf, TOLERANCE_MS } from '../energy/power';
import { modeName, modeText } from '../energy/streams';
import { dateIn, formatMinute, withUnit } from '../format';
import { momentText, shortMomentText } from './notes';
import { KINDS, type Period } from './period';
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
  /** Without the grid. */
  readonly islanded: readonly Time[];
  /**
   * Each one up to the next. Where nothing was measured in between, nobody knows when the mode was changed. It
   * is shown where another one was found.
   */
  readonly modes: readonly (Time & { readonly mode: Event['mode'] })[];
  /** When they were fetched. What lasted until then goes on. */
  readonly asked: number;
}

/** Kinds that a newer server may know in addition are left out. */
export function eventsOf({ periods }: Pick<Periods, 'periods'>, asked: number): Events {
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
  return {
    missing: of('missing'),
    restraint: of('restraint'),
    faults: of('fault'),
    islanded: of('islanded'),
    modes,
    asked,
  };
}

export const NO_EVENTS: Events = {
  missing: [],
  restraint: [],
  faults: [],
  islanded: [],
  modes: [],
  asked: 0,
};

/** Green is how it is nearly always. Only something else is marked. */
const unusual = ({ modes }: Events) => modes.filter(({ mode }) => mode !== 'green');
const hasModes = (events: Events) => unusual(events).length > 0;

/** The names of the rows, which are short enough for the room beside the charts. */
const LANES = { mode: 'モード', restraint: '抑制', fault: '異常', islanded: '自立' };

/** What lies behind the curves and below them, in minutes since the start of the axis. */
export function onTimeAxis(events: Events, start: number): { marks: Mark[]; lanes: Lane[] } {
  const spanOf = (time: Time) => ({
    from: (time.start - start) / MINUTE_MS,
    to: (time.end - start) / MINUTE_MS,
  });
  const { missing, restraint, faults, islanded } = events;
  const modes = hasModes(events) ? events.modes : [];
  return {
    marks: [
      ...missing.map((time): Mark => ({ look: 'missing', ...spanOf(time) })),
      ...restraint.map((time): Mark => ({ look: 'tint', isInFirst: true, ...spanOf(time) })),
      ...[...faults, ...islanded].map((time): Mark => ({ look: 'tint', ...spanOf(time) })),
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
      islanded.map((time) => ({ look: 'high', ...spanOf(time) })),
    ),
  };
}

/** Only those with something in them. */
function lanesOf(
  modes: LaneItem[],
  restraint: LaneItem[],
  faults: LaneItem[],
  islanded: LaneItem[],
): Lane[] {
  return [
    { name: LANES.mode, items: modes },
    { name: LANES.restraint, items: restraint },
    { name: LANES.fault, items: faults },
    { name: LANES.islanded, items: islanded },
  ].filter(({ items }) => items.length > 0);
}

/**
 * The same below bars, of which each has one place on the axis. When the output was restrained, when there was a
 * fault and when the grid was not used is known for each bar, and marked for all of it: a minute of a month could not be found again.
 */
export function onBarAxis(events: Events, rows: readonly Row[]): Lane[] {
  const placeOf = (time: number) => {
    const index = rows.findIndex(({ item }) => time < limitsOf(item).end);
    const row = rows[index];
    if (!row) return rows.length;
    const { start, end } = limitsOf(row.item);
    return index + Math.max((time - start) / (end - start), 0);
  };
  const blocks = (look: 'low' | 'high', isMeant: (item: EnergyItem) => boolean): LaneItem[] =>
    rows.flatMap(({ item }, index) =>
      isMeant(item) ? [{ look, from: index + EDGE, to: index + 1 - EDGE }] : [],
    );
  return lanesOf(
    unusual(events).map(({ start, end, mode }) => ({
      ...{ look: 'part', text: modeName(mode) },
      ...{ from: placeOf(start), to: placeOf(end) },
    })),
    blocks('low', isRestrained),
    blocks('high', isFaulty),
    blocks('high', isIslanded),
  );
}

/** Beside a block, so that each day has its own. In places. */
const EDGE = 0.15;

const isWithin = (time: Time, { start, end }: Time) => time.start < end && time.end > start;

/** What was different from usual at some time, in words. `isShown` leaves out what one can see. */
export function wordsAt(events: Events, time: Time, isShown = false): string[] {
  const of = <T extends Time>(some: readonly T[]) => some.filter((one) => isWithin(one, time));
  const words = hasModes(events) ? of(events.modes).map(({ mode }) => modeText(mode)) : [];
  // Most of them say themselves that they are modes.
  const name = isShown && words.some((word) => word?.includes('モード')) ? '' : 'モード：';
  return [
    ...(of(events.missing).length > 0 ? ['測定が途切れた時間'] : []),
    ...(of(events.restraint).length > 0 ? ['出力抑制'] : []),
    ...new Set(of(events.faults).map(({ code }) => `異常${codeText(code)}`)),
    ...(of(events.islanded).length > 0 ? [ISLANDED] : []),
    ...(words.length > 0 ? [`${name}${words.join(' → ')}`] : []),
  ];
}

const ISLANDED = '自立運転';

/** The meaning of the numbers is not public. */
export const codeText = (...codes: (number | null)[]) => {
  const known = codes.filter((code) => code !== null);
  return known.length === 0 ? '' : `（${withUnit('コード', known.join('、'))}）`;
};

/**
 * When the output was restrained, when there was a fault and when the grid was not used, in minutes. Everything that says how long takes it
 * from here: a period also has the minutes without a reading in between.
 */
const restrainedIn = (items: readonly EnergyItem[]) =>
  items.reduce((sum, { restrained }) => sum + restrained, 0);
const faultyIn = (items: readonly EnergyItem[]) =>
  items.reduce((sum, { faulty }) => sum + faulty, 0);
const islandedIn = (items: readonly EnergyItem[]) =>
  items.reduce((sum, { islanded }) => sum + islanded, 0);

/** The codes of all faults within some items. These themselves have only the last one. */
function codesIn({ faults }: Events, items: readonly EnergyItem[]): (number | null)[] {
  const codes = items.filter(isFaulty).flatMap((item) => {
    const within = faults.filter((fault) => isWithin(fault, limitsOf(item)));
    return within.length > 0 ? within.map(({ code }) => code) : [item.fault_code];
  });
  return [...new Set(codes)];
}

const isRestrained = (item: EnergyItem) => restrainedIn([item]) > 0;
const isFaulty = (item: EnergyItem) => faultyIn([item]) > 0;
const isIslanded = (item: EnergyItem) => islandedIn([item]) > 0;

/** So many changes of the mode are said one by one. */
const MOST_CHANGES = 3;

/** What was different from usual within a bar, in words. `period` is that of all bars. */
export function wordsOf(events: Events, { item }: Row, period: Period, timeZone: string): string[] {
  const { start, end } = limitsOf(item);
  const changes = events.modes
    .slice(1)
    .filter((change) => start <= change.start && change.start < end);
  const { unit } = KINDS[period.kind];
  const isWithinDay = unit === 'hour' || unit === 'day';
  const when = (time: number) =>
    isWithinDay ? formatMinute(time, timeZone) : momentText(time, timeZone, period);
  return [
    ...(isRestrained(item) ? [`出力抑制：${durationText(restrainedIn([item]))}`] : []),
    ...(isFaulty(item)
      ? [`異常：${durationText(faultyIn([item]))}${codeText(...codesIn(events, [item]))}`]
      : []),
    ...(isIslanded(item) ? [`${ISLANDED}：${durationText(islandedIn([item]))}`] : []),
    ...(changes.length > MOST_CHANGES
      ? [`モードの切り替え：${withUnit(changes.length, '回')}`]
      : changes.map(({ start, mode }) => `${withUnit(when(start), 'から')}${modeText(mode)}`)),
  ];
}

/** 「1時間35分」 */
export function durationText(minutes: number): string {
  const [hours, rest] = [Math.floor(minutes / 60), Math.round(minutes % 60)];
  return [hours > 0 && withUnit(hours, '時間'), (rest > 0 || hours === 0) && withUnit(rest, '分')]
    .filter(Boolean)
    .join('');
}

/** So many times are said one by one. */
const MOST_TIMES = 3;

/**
 * What the marks below and behind the curves are about, for everybody to read. `items` are the hours or days of
 * the period, if they are there.
 */
export function notesOnTime(
  events: Events,
  items: readonly EnergyItem[],
  period: Period,
  timeZone: string,
): string[] {
  const { faults, islanded, asked } = events;
  const isPresent = dateIn(asked, timeZone) < period.to;
  const text = ({ start, end }: Time) => {
    const [first, last, next] = [start, end - 1, end].map((time) => dateIn(time, timeZone));
    const from = shortMomentText(start, timeZone, period);
    if (isPresent && asked - end <= TOLERANCE_MS) return `${from}～（継続中）`;
    if (first !== last) return `${from}～${shortMomentText(end, timeZone, period)}`;
    // Midnight is of the next day.
    return `${from}～${next === last ? formatMinute(end, timeZone) : '24:00'}`;
  };
  const restrained = restrainedIn(items);
  const list = (name: string, times: readonly string[]) => {
    const others = times.length - MOST_TIMES;
    const first = times.slice(0, MOST_TIMES).join('、');
    return times.length === 0
      ? []
      : [`${name}：${first}${others > 0 ? `、ほか${withUnit(others, '件')}` : ''}`];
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
    ...list(ISLANDED, islanded.map(text)),
    ...(restrained > 0 ? [`出力抑制：合計${durationText(restrained)}`] : []),
  ];
}

const UNUSUAL = 'グリーンモード以外';

/** Something that was different from usual, and in which rows. */
export interface Unusual {
  readonly kind: 'mode' | 'fault' | 'islanded' | 'restraint';
  readonly name: string;
  /** 「（コード101）」, or nothing. */
  readonly about: string;
  /** How long, `null` if that is not counted. */
  readonly minutes: number | null;
  readonly isMeant: (row: Row) => boolean;
}

/** Everything of some days, months or years that was different from usual. */
export function unusualIn(events: Events, rows: readonly Row[]): Unusual[] {
  const byMode = new Map<string, Time[]>();
  for (const { start, end, mode } of unusual(events)) {
    const name = modeText(mode) ?? '';
    byMode.set(name, [...(byMode.get(name) ?? []), { start, end }]);
  }
  const modes = [...byMode].map(
    ([name, times]): Unusual => ({
      ...{ kind: 'mode', name, about: '', minutes: null },
      isMeant: ({ item }) => times.some((time) => isWithin(time, limitsOf(item))),
    }),
  );
  const items = rows.map(({ item }) => item);
  const counted = (
    [
      { kind: 'fault', about: codeText(...codesIn(events, items)), minutesIn: faultyIn },
      { kind: 'islanded', about: '', minutesIn: islandedIn },
      { kind: 'restraint', about: '', minutesIn: restrainedIn },
    ] as const
  ).map(
    ({ kind, about, minutesIn }): Unusual => ({
      ...{ kind, name: COUNTED[kind], about, minutes: minutesIn(items) },
      isMeant: ({ item }) => minutesIn([item]) > 0,
    }),
  );
  return [...modes, ...counted.filter(({ minutes }) => minutes !== 0)];
}

/**
 * For how long nothing was measured, and in which rows, but without single readings that are missing. These would be in
 * the total although no day has enough of them to be named. `null` if there was no such time.
 */
export function missingIn({ missing }: Events): Pick<Unusual, 'minutes' | 'isMeant'> | null {
  if (missing.length === 0) return null;
  return {
    minutes: missing.reduce((sum, { start, end }) => sum + end - start, 0) / MINUTE_MS,
    isMeant: ({ item }) => missing.some((time) => isWithin(time, limitsOf(item))),
  };
}

/** What is counted by its readings, by its name. */
export const COUNTED = { fault: '異常', islanded: ISLANDED, restraint: '出力抑制' } as const;

/** The same for bars, by their names. */
export function notesOnBars(
  events: Events,
  rows: readonly Row[],
  unit: 'day' | 'month' | 'year',
): string[] {
  const all = unusualIn(events, rows);
  const when = ({ isMeant }: Unusual) => namesOf(rows, unit, isMeant);
  const modes = all.filter(({ kind }) => kind === 'mode');
  return [
    ...(modes.length > 0
      ? [`${UNUSUAL}：${modes.map((one) => `${one.name}（${when(one)}）`).join('、')}`]
      : []),
    ...all
      .filter(({ kind }) => kind !== 'mode')
      .map((one) => `${one.name}：${when(one)}${one.about}`),
  ];
}
