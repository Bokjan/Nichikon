import type { LiveSnapshot } from '../live/connection';
import type { Condition } from '../present/condition';
import type { Event } from './useEvents';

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
  const over = new Set<Event['kind']>();
  if (status !== 'connected' || state?.collector.connection !== 'online') return over;
  over.add('collector_offline');
  if (state.collector.device !== 'found') return over;
  over.add('device_not_found');
  if (isStale) return over;
  if (reading?.value.fault === false) over.add('fault');
  if (state.grid === 'connected') over.add('islanded');
  return over;
}
