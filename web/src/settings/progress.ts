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
  | 'different_device'
  | 'device_of_other_site'
  | 'device_of_this_site_differs';

export interface Progress {
  /** The one that is under way. `null` if all are done. */
  readonly step: Step | null;
  /** Why it does not go on by itself. */
  readonly problem: Problem | null;
}

/**
 * How far the installation of a collector has come.
 *
 * The device is looked at before the connection: a collector whose device is refused is disconnected, so
 * it would seem as if it had never been there.
 */
export function progressOf(settings: SiteSettings): Progress {
  const { credentials, refused_device, refused_connection, has_reading } = settings;
  if (has_reading) return { step: null, problem: null };
  if (credentials.length === 0) return { step: 'credential', problem: null };
  if (refused_device === 'other_site') return { step: 'device', problem: 'device_of_other_site' };
  if (refused_device === 'other_device') {
    return { step: 'device', problem: 'device_of_this_site_differs' };
  }
  const online = credentials.filter(({ connection }) => connection === 'online');
  if (online.length === 0) {
    return { step: 'connection', problem: refused_connection?.reason ?? null };
  }
  if (online.some(({ device }) => device === 'found')) return { step: 'reading', problem: null };
  if (online.some(({ device }) => device === 'other_device_found')) {
    return { step: 'device', problem: 'different_device' };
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
    advice: `蓄電システムの電源と、collector と同じ家のネットワークにつながっていることを確認してください。collector を動かしているコンピューターのファイアウォールは、UDP ${withUnit(3610, '番')}の受信を許可してください。自動で探し続けますが、間隔はだんだん長くなります（最長 ${withUnit(1, '時間')}）。すぐに探すには、collector を起動し直してください。`,
  },
  different_device: {
    title: '前に使っていたものとは別の蓄電システムが見つかりました',
    advice:
      '機器を交換したときは、collector を止め、データ用のフォルダーにある device.json を削除してから、起動し直してください。',
  },
  device_of_other_site: {
    title: 'この蓄電システムは、別の家に登録されています',
    advice:
      'ご自分の別の家なら、その家の設定で機器を外してください。譲り受けた機器なら、前の所有者に外してもらってください。外した後、collector を起動し直すと、すぐにつながります。',
  },
  device_of_this_site_differs: {
    title: '登録とは別の蓄電システムが見つかりました',
    advice:
      '機器を交換したときは、この家の設定で、登録されている機器を外してください。外した後、collector を起動し直すと、すぐにつながります。',
  },
};
