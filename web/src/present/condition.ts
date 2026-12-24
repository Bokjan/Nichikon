import type { Site } from '../api/client';
import { withUnit } from '../format';
import type { LiveSnapshot } from '../live/connection';

/** From this age on, a reading says nothing about the present. One comes at least every minute. */
export const OLD_S = 3 * 60;

/** Why the values on the screen are not those of the present. */
export type Cause = 'server' | 'collector' | 'device' | 'other_device' | 'several_devices' | 'old';

/** Why there are no values at all. It is not a fault, but takes some time or an installation. */
export type Reason = 'no_collector' | 'no_reading';

export interface Condition {
  /** What to tell the user. Only one thing, even if several are true. */
  readonly notice: Cause | Reason | null;
  /** There are values, but they must not look like those of the present. */
  readonly isStale: boolean;
}

/**
 * Judges what the screen shows.
 *
 * The order goes from here to the device, because each step hides those behind it: without the
 * server, nobody knows whether the collector is connected, and without the collector, what it last
 * said about the device is old. The age comes last. It is a consequence of all the others, and only
 * tells something if none of them is known.
 *
 * A collector that is expected back is none of them. Until it is there, the values are shown as old
 * once they are, but there is nothing that the user could do.
 */
export function judge(
  { reading, state, isLost, isSettled }: LiveSnapshot,
  isOld: boolean,
): Condition {
  const notice = (notice: Cause) => ({ notice, isStale: reading !== null });
  if (isLost) return notice('server');
  if (state) {
    const { connection, device, last_seen_at } = state.collector;
    if (connection === 'connecting') return { notice: null, isStale: reading !== null && isOld };
    if (connection === 'offline') {
      return !reading && last_seen_at === null
        ? { notice: 'no_collector', isStale: false }
        : notice('collector');
    }
    if (device === 'not_found') return notice('device');
    if (device === 'other_device_found') return notice('other_device');
    if (device === 'several_devices_found') return notice('several_devices');
    if (!reading && isSettled) return { notice: 'no_reading', isStale: false };
  }
  if (!reading || !isOld) return { notice: null, isStale: false };
  // When the user or something on the way to the device has just come back, the last values are old,
  // but new ones come in a moment. They are not shown as new, but nothing is wrong either.
  return isSettled ? notice('old') : { notice: null, isStale: true };
}

export interface NoticeText {
  readonly title: string;
  /** What it means, or what can be done about it. */
  readonly advice: string;
  /** Where the owner can do something about it: a screen of the home. */
  readonly link?: { readonly label: string; readonly to: 'settings' | 'settings/setup' };
}

/** Whoever looks may not know what a collector is, but the owner has installed it. */
export function noticeText(notice: Cause | Reason, role: Site['role']): NoticeText {
  const isOwner = role === 'owner';
  const settings = isOwner && { link: { label: '設定を開く', to: 'settings' } as const };
  const setup = isOwner && { link: { label: '手順を見る', to: 'settings/setup' } as const };
  switch (notice) {
    case 'server':
      return {
        title: 'サーバーに接続できません',
        advice:
          'お使いの端末の通信環境を確認してください。つながると、自動で最新の値に変わります。',
      };
    case 'collector':
      return {
        title: '家の収集機器（collector）と通信できません',
        advice: `家のインターネットと、収集機器の電源を確認してください。発電や蓄電池の故障とは限りません。${
          isOwner
            ? '収集機器を再起動した後は、collector をもう一度動かす必要があります。手順は設定にあります。'
            : ''
        }`,
        ...settings,
      };
    case 'device':
      return {
        title: '蓄電システムが応答しません',
        advice: '蓄電システムの電源と、家のネットワークへの接続を確認してください。',
      };
    case 'other_device':
      return {
        title: '登録とは別の蓄電システムが見つかりました',
        advice: isOwner
          ? '機器を交換したときは、登録の変更が必要です。'
          : '機器を交換したときは、家の所有者による登録の変更が必要です。',
        ...settings,
      };
    case 'several_devices':
      return {
        title: '蓄電システムが複数見つかりました',
        advice: isOwner
          ? 'どれを使うかを、選ぶ必要があります。'
          : 'どれを使うかを、家の所有者が選ぶ必要があります。',
        ...setup,
      };
    case 'old':
      return {
        title: '新しい測定値が届いていません',
        advice:
          'しばらく待っても変わらないときは、収集機器（collector）と蓄電システムの電源を確認してください。',
      };
    case 'no_collector':
      return {
        title: 'まだ測定を始めていません',
        advice: isOwner
          ? '家の収集機器（collector）を動かすと、ここに発電や蓄電池の様子が表示されます。'
          : '家の所有者が収集機器を動かすと、ここに発電や蓄電池の様子が表示されます。',
        ...setup,
      };
    case 'no_reading':
      return {
        title: '最初の測定値を待っています',
        advice: `収集機器とはつながっています。ふつうは ${withUnit(1, '分')}ほどで表示されます。`,
        ...setup,
      };
  }
}
