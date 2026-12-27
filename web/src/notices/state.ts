import type { LiveSnapshot } from '../live/connection';
import type { Condition } from '../present/condition';
import type { Event } from './useEvents';
import { isKnown } from './words';

/**
 * What to say if there is no notice: no more than is known. That there is nothing is only said if the server, the
 * collector and the device have just said so.
 */
export function calmText({ status, state, reading }: LiveSnapshot, { isStale }: Condition): string {
  if (status !== 'connected' || !state) return '接続しています…';
  const { connection, device } = state.collector;
  if (connection === 'connecting') return 'コレクターの接続を待っています。';
  if (!reading || isStale || connection !== 'online' || device !== 'found')
    return '確認しています…';
  const unknown = [
    reading.value.fault === null && '機器の異常の有無',
    state.grid === null && '自立運転中かどうか',
  ].filter(Boolean);
  if (unknown.length === 0) return '異常はありません。';
  return `お知らせはありません。${unknown.join('と、')}は分かりません。`;
}

/**
 * The kinds that are not the case now. For the list they can go on for up to two minutes more, since it goes by the
 * readings of full minutes. Without this, they would be nowhere on the screen in between.
 */
export function overNow(
  { status, state, reading }: LiveSnapshot,
  { isStale }: Condition,
): ReadonlySet<Event['kind']> {
  // Each of these says something only while the one before it is so.
  const isOnline = status === 'connected' && state?.collector.connection === 'online';
  const isFound = isOnline && state.collector.device === 'found';
  const isPresent = isFound && !isStale;
  return kindsIn({
    collector_offline: isOnline,
    device_not_found: isFound,
    fault: isPresent && reading?.value.fault === false,
    islanded: isPresent && state.grid === 'connected',
  });
}

/** The kinds that the notices of 「今」 tell of, see `noticesOf`. */
export function toldNow(
  { state, reading }: LiveSnapshot,
  { notice }: Condition,
): ReadonlySet<Event['kind']> {
  return kindsIn({
    collector_offline: notice === 'collector',
    device_not_found: notice === 'device',
    fault: reading?.value.fault === true,
    islanded: state?.grid === 'islanded',
  });
}

/** Every kind has to be there, so that none is forgotten. */
const kindsIn = (all: Record<Event['kind'], boolean>): ReadonlySet<Event['kind']> =>
  new Set((Object.keys(all) as Event['kind'][]).filter((kind) => all[kind]));

/**
 * Whether an event is on the screen: as a row, or in 「今」 if it goes on. The two parts can differ for some minutes,
 * for example as long as the stream has not said anything. Then one that goes on can be in neither.
 */
export function isShown(
  { kind, ending }: Event,
  over: ReadonlySet<Event['kind']>,
  told: ReadonlySet<Event['kind']>,
): boolean {
  return isKnown({ kind }) && (ending !== 'ongoing' || over.has(kind) || told.has(kind));
}
