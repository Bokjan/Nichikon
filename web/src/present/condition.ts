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
 *
 * The server records when `collector` and `device` were the case, by the same rule: see `Memory` in
 * `crates/server/src/events.rs`.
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
  readonly link?: {
    readonly label: string;
    readonly to: `settings/${'device' | 'collector' | 'setup'}`;
  };
}

/**
 * The name of our module is the same for everybody. It is explained where the owner meets it for the first time.
 *
 * `place` is where the values appear once they are there.
 */
export function noticeText(notice: Cause | Reason, role: Site['role'], place = 'ここ'): NoticeText {
  const isOwner = role === 'owner';
  // The names are those of the rows in the settings.
  const device = isOwner && {
    link: { label: '「蓄電システム」を開く', to: 'settings/device' } as const,
  };
  const collector = isOwner && {
    link: { label: '「コレクター」を開く', to: 'settings/collector' } as const,
  };
  const setup = isOwner && { link: { label: '手順を見る', to: 'settings/setup' } as const };
  switch (notice) {
    case 'server':
      return {
        title: 'サーバーに接続できません',
        advice: 'お使いの端末の通信環境を確認してください。つながると自動で最新の値に変わります。',
      };
    case 'collector':
      return {
        title: 'コレクターと通信できません',
        advice: `設置場所のインターネット接続と、コレクターを動かしているコンピューターの電源を確認してください。発電や蓄電池の故障とは限りません。${
          isOwner ? 'コレクターの状態を確認する手順は、設定の「コレクター」にあります。' : ''
        }`,
        ...collector,
      };
    case 'device':
      return {
        title: '蓄電システムが応答しません',
        advice: '蓄電システムの電源と、ネットワークへの接続を確認してください。',
      };
    case 'other_device':
      return {
        title: '別の蓄電システムが見つかりました',
        advice: isOwner
          ? '機器を交換した場合は、設定で切り替えてください。'
          : '機器を交換した場合は、所有者が設定で切り替える必要があります。',
        ...device,
      };
    case 'several_devices':
      return {
        title: '蓄電システムが複数見つかりました',
        advice: isOwner
          ? 'どれを使うか選んでください。'
          : 'どれを使うか、所有者が選ぶ必要があります。',
        ...device,
      };
    case 'old':
      return {
        title: '新しい測定値が届いていません',
        advice:
          'しばらく待っても変わらない場合は、コレクターを動かしているコンピューターと、蓄電システムの電源を確認してください。',
      };
    case 'no_collector':
      return {
        title: 'まだ測定を始めていません',
        advice: isOwner
          ? `コレクター（住まいの中で蓄電システムの値を読み取るプログラム）を動かすと、${place}に発電や蓄電池の様子が表示されます。`
          : `所有者が準備を終えると、${place}に発電や蓄電池の様子が表示されます。`,
        ...setup,
      };
    case 'no_reading':
      return {
        title: '最初の測定値を待っています',
        advice: `コレクターとはつながっています。ふつうは${withUnit(1, '分')}ほどで表示されます。`,
        ...setup,
      };
  }
}
