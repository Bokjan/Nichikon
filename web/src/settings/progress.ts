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
  const { credentials, device, had_device, refused_connection } = settings;
  // Not any reading of the home: it may be of a device that has been released.
  if (device?.has_reading) return { step: null, problem: null };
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
    title: '失効した認証情報が使われています',
    advice:
      'collector を止めて、新しい認証情報で再起動してください。古い collector がほかに動いていないかも確認してください。',
  },
  collector_too_old: {
    title: 'collector のバージョンが古すぎます',
    advice: 'このサーバーに合う新しいバージョンに更新してから、再起動してください。',
  },
  collector_too_new: {
    title: 'サーバーのバージョンが古すぎます',
    advice:
      'collector のほうが新しいバージョンです。サーバーを更新するか、サーバーと同じバージョンの collector を使ってください。',
  },
  clock_skew: {
    title: 'collector を動かしているコンピューターの時計がずれています',
    advice: `サーバーとの差が ${withUnit(1, '分')}を超えています。時刻を自動で合わせる設定にしてください。直ると自動でつながります。`,
  },
  device_not_found: {
    title: '蓄電システムが見つかりません',
    advice: `蓄電システムの電源が入っていて、collector と同じネットワークにつながっているか確認してください。collector を動かしているコンピューターのファイアウォールでは、UDP ${withUnit(3610, '番')}の受信を許可してください。自動で探し続けますが、間隔はだんだん長くなります（最長 ${withUnit(1, '時間')}）。すぐに探すには、collector を再起動してください。`,
  },
  several_devices: {
    title: '蓄電システムが複数見つかりました',
    advice:
      '同じネットワークに、よその機器があるのかもしれません。collector にはどれがご自分の機器か分からないため、下の手順で選んでください。',
  },
  former_device: {
    title: '以前登録していた蓄電システムが見つかりました',
    advice:
      '登録中の機器は応答していません。以前の機器に戻す場合は、「この機器に切り替える」を押してください。戻さない場合は、登録中の機器の電源と、ネットワークへの接続を確認してください。',
  },
  unconfirmed_device: {
    title: '蓄電システムが見つかりました',
    advice: '製造番号を確認し、ご自分の機器であれば「この機器を登録する」を押してください。',
  },
  released_device: {
    title: '見つかったのは、以前登録していた機器だけです',
    advice:
      'この機器に戻す場合は、「この機器を登録する」を押してください。別の機器を登録する場合は、その機器の電源と、ネットワークへの接続を確認してください。見つかるとここに表示されます。すぐに探すには、collector を再起動してください。',
  },
  new_device: {
    title: '新しい蓄電システムが見つかりました',
    advice:
      '機器を交換した場合は、「この機器に切り替える」を押してください。交換していない場合は、元の機器の電源と、ネットワークへの接続を確認してください。',
  },
  new_device_by_hand: {
    title: '新しい蓄電システムが見つかりました',
    advice:
      '機器を交換した場合は、切り替えが必要です。手順は、見つかった機器の情報の下にあります。交換していない場合は、元の機器の電源と、ネットワークへの接続を確認してください。',
  },
  device_in_use: {
    title: '別の蓄電システムが見つかりました',
    advice: `登録中の機器は、別の collector が読み取っています。一つの住まいに登録できる機器は ${withUnit(1, '台')}だけです。別の機器を見つけた collector が不要なら、止めてください。`,
  },
  device_of_other_site: {
    title: 'この蓄電システムは別の住まいに登録されています',
    advice:
      'ご自分の別の住まいに登録している場合は、その設定で機器を外してください。譲り受けた機器の場合は、前の所有者に外してもらってください。外した後に collector を再起動すると、すぐにつながります。',
  },
  device_of_this_site_differs: {
    title: '別の蓄電システムが見つかりました',
    advice:
      '機器を交換した場合は、collector を再起動してください。見つかった機器の情報がこの画面に表示され、切り替えられるようになります。',
  },
};
