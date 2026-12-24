import type { SiteSettings } from '../api/client';
import { withUnit } from '../format';

/** What is still missing before a home shows its first reading, in the order in which it is done. */
export const STEPS = ['credential', 'connection', 'device', 'reading'] as const;
export type Step = (typeof STEPS)[number];

export type Problem =
  | 'token_revoked'
  | 'collector_too_old'
  | 'collector_too_new'
  | 'clock_skew'
  | 'device_not_found'
  | 'several_devices'
  | 'new_device'
  | 'former_device'
  | 'unconfirmed_device'
  | 'released_device'
  | 'new_device_by_hand'
  | 'device_in_use'
  | 'device_of_other_site'
  | 'device_of_this_site_differs';

export interface Progress {
  /** The one that is under way. `null` if all are done. */
  readonly step: Step | null;
  /** Why it does not go on by itself. */
  readonly problem: Problem | null;
}

/** What is wrong about which device the home has. */
export function deviceProblem(settings: SiteSettings): Problem | null {
  const { credentials, device, refused_device, other_device } = settings;
  switch (other_device?.registration) {
    case 'possible':
      if (device) return other_device.was_registered ? 'former_device' : 'new_device';
      return other_device.was_registered ? 'released_device' : 'unconfirmed_device';
    case 'by_hand':
      return 'new_device_by_hand';
    case 'device_in_use':
      return 'device_in_use';
    case 'other_site':
      return 'device_of_other_site';
  }
  // Which one it was is forgotten when the server is restarted.
  if (refused_device === 'other_site') return 'device_of_other_site';
  if (refused_device === 'other_device') return 'device_of_this_site_differs';
  const online = credentials.filter(({ connection }) => connection === 'online');
  const isFound = online.some(({ device }) => device === 'found');
  const hasSeveral = online.some(({ device }) => device === 'several_devices_found');
  return hasSeveral && !isFound ? 'several_devices' : null;
}

/**
 * How far the installation of a collector has come.
 *
 * The device is looked at before the connection: a collector whose device is refused is disconnected, so
 * it would seem as if it had never been there.
 */
export function progressOf(settings: SiteSettings): Progress {
  const { credentials, device, had_device, refused_connection, has_reading } = settings;
  // The readings may be those of a device that has been released.
  if (has_reading && device) return { step: null, problem: null };
  if (credentials.length === 0) return { step: 'credential', problem: null };
  const problem = deviceProblem(settings);
  // Another collector reads the right one then, and goes on.
  if (problem && problem !== 'device_in_use') return { step: 'device', problem };
  const online = credentials.filter(({ connection }) => connection === 'online');
  if (online.length === 0) {
    return { step: 'connection', problem: refused_connection?.reason ?? null };
  }
  // Right after a release, the collector has not said yet that it searches again.
  const isReleased = had_device && !device;
  if (!isReleased && online.some(({ device }) => device === 'found')) {
    return { step: 'reading', problem: null };
  }
  const isMissing = online.some(({ device }) => device === 'not_found');
  return { step: 'device', problem: isMissing ? 'device_not_found' : null };
}

export interface ProblemText {
  readonly title: string;
  readonly advice: string;
}

/** What to tell the owner, who has installed the collector or is about to. */
export const PROBLEMS: Record<Problem, ProblemText> = {
  token_revoked: {
    title: '失効した認証情報で接続しようとしています',
    advice:
      'collector を止めて、新しい認証情報で起動し直してください。止めた collector が残っていないかも確かめてください。',
  },
  collector_too_old: {
    title: 'collector が古すぎます',
    advice: 'このサーバーに合う新しい版に更新してから、起動し直してください。',
  },
  collector_too_new: {
    title: 'サーバーが古すぎます',
    advice:
      'collector のほうが新しい版です。サーバーを更新するか、サーバーと同じ版の collector を使ってください。',
  },
  clock_skew: {
    title: 'collector を動かしているコンピューターの時計がずれています',
    advice: `サーバーとの差が ${withUnit(1, '分')}を超えています。時刻を自動で合わせる設定にしてください。直ると、自動でつながります。`,
  },
  device_not_found: {
    title: '蓄電システムが見つかりません',
    advice: `蓄電システムの電源と、collector と同じ家のネットワークにつながっていることを確認してください。collector を動かしているコンピューターのファイアウォールは、UDP ${withUnit(3610, '番')}の受信を許可してください。自動で探し続けます。はじめて探すときは、最初の ${withUnit(15, '分')}は約 ${withUnit(1, '分')}ごとに、その後は間隔をだんだん長くします（最長 ${withUnit(1, '時間')}）。すぐに探すには、collector を起動し直してください。`,
  },
  several_devices: {
    title: '蓄電システムが複数見つかりました',
    advice:
      '同じネットワークに、よその機器が見えているのかもしれません。どれがご自分の機器かは、collector には分かりません。下の手順で選んでください。',
  },
  former_device: {
    title: '前に登録していた蓄電システムが見つかりました',
    advice:
      '登録されている機器は、応答していません。前の機器に戻すときは、「この機器に切り替える」を押してください。戻さないときは、登録されている機器の電源と、家のネットワークへの接続を確認してください。',
  },
  unconfirmed_device: {
    title: '蓄電システムが見つかりました',
    advice: '製造番号を確かめて、ご自分の機器なら、「この機器を登録する」を押してください。',
  },
  released_device: {
    title: '見つかったのは、前に登録していた機器だけです',
    advice:
      'この機器に戻すときは、「この機器を登録する」を押してください。別の機器を登録するときは、その機器の電源と、家のネットワークへの接続を確認してください。見つかると、ここに表示されます。すぐに探すには、collector を起動し直してください。',
  },
  new_device: {
    title: '新しい蓄電システムが見つかりました',
    advice:
      '機器を交換したときは、「この機器に切り替える」を押してください。交換していないときは、元の機器の電源と、家のネットワークへの接続を確認してください。',
  },
  new_device_by_hand: {
    title: '新しい蓄電システムが見つかりました',
    advice:
      '機器を交換したときは、切り替えが必要です。手順は、見つかった機器の情報の下にあります。交換していないときは、元の機器の電源と、家のネットワークへの接続を確認してください。',
  },
  device_in_use: {
    title: '登録とは別の蓄電システムが見つかりました',
    advice: `登録されている機器は、もう一つの collector が読み取っています。${withUnit(1, '軒')}の家に登録できる機器は ${withUnit(1, '台')}だけです。別の機器を見つけた collector が要らなければ、止めてください。`,
  },
  device_of_other_site: {
    title: 'この蓄電システムは、別の家に登録されています',
    advice:
      'ご自分の別の家なら、その家の設定で機器を外してください。譲り受けた機器なら、前の所有者に外してもらってください。外した後、collector を起動し直すと、すぐにつながります。',
  },
  device_of_this_site_differs: {
    title: '登録とは別の蓄電システムが見つかりました',
    advice:
      '機器を交換したときは、collector を起動し直してください。見つかった機器の情報がこの画面に表示され、切り替えられるようになります。',
  },
};
