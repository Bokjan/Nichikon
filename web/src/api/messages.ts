import { withUnit } from '../format';
import type { Account, PasswordSet } from './client';
import { ApiError, type ClientErrorCode, type ErrorCode } from './errors';
import { PASSWORD_RULE, SHORTEST_PASSWORD } from './passwordRule';

/** The compiler sees to it that no code of the server is missing. */
const MESSAGES: Record<ErrorCode | ClientErrorCode, string> = {
  invalid_request: '入力内容を確認してください。',
  unauthenticated: 'もう一度ログインしてください。',
  invalid_credentials: 'ユーザー名またはパスワードが違います。',
  wrong_password: '現在のパスワードが違います。',
  password_too_short: `パスワードは ${withUnit(SHORTEST_PASSWORD, '文字')}以上にしてください。`,
  password_too_long: 'パスワードが長すぎます。短くしてください。',
  password_too_simple: PASSWORD_RULE,
  password_invalid_characters: '使えない文字が含まれています（半角の英数字と記号だけが使えます）。',
  not_owner: 'この操作は、家の所有者だけができます。',
  not_admin: 'この操作は、サーバーの管理者だけができます。',
  invalid_username:
    'ユーザー名には、半角の英数字と . _ @ + - だけが使えます。空白や日本語は使えません。',
  username_taken: 'このユーザー名は、すでに使われています。別の名前にしてください。',
  already_member: 'このアカウントでは、すでに見られます。招待はまだ使われていません。',
  other_user:
    '別のタブで、ログインしているユーザーが替わりました。表示を確かめてから、もう一度お試しください。',
  too_many_invitations: `招待の上限（${withUnit(20, '人')}）に達しています。使われていない招待を取り消してください。家の共有では、すでに見られる人も数えます。`,
  too_many_new_users: `招待で増やせるのは、${withUnit(30, '日間')}に ${withUnit(20, '人')}までです。使われていない招待のほか、あなたを招待した人や、同じ人から招待された人の分も合わせて数えます。日を改めるか、サーバーの管理者に招待を頼んでください。`,
  owner_cannot_leave: '所有者は、自分の家から抜けられません。',
  invalid_name: `改行のない ${withUnit('1～50', '文字')}で入力してください。`,
  invalid_timezone: 'このタイムゾーンは使えません。別のものを選んでください。',
  name_taken: '同じ名前の家を、すでに持っています。別の名前にしてください。',
  too_many_sites: `持てる家は ${withUnit(10, '軒')}までです。`,
  too_many_collectors: `認証情報は ${withUnit(1, '軒')}に ${withUnit(10, '件')}までです。使っていないものを失効させてください。`,
  device_changed:
    '切り替えられませんでした。見つかった機器か、登録されている機器の状態が変わっています。画面の内容を確かめてから、もう一度お試しください。',
  device_elsewhere: 'この機器は、別の家に登録されています。',
  invalid_link: 'このリンクは使えません。',
  forbidden_origin: 'このアドレスからは操作できません。いつものアドレスで開き直してください。',
  not_found: '見つかりません。',
  method_not_allowed: 'この操作はできません。画面を再読み込みしてください。',
  request_too_large: '入力が長すぎます。',
  unsupported_media_type: 'この操作はできません。画面を再読み込みしてください。',
  too_many_attempts:
    'パスワードの誤りが続いたため、一時的に止めています。しばらく待ってからお試しください。',
  too_many_streams: '開いている画面が多すぎます。使っていないタブやウィンドウを閉じてください。',
  internal: 'サーバーで問題が起きました。',
  unavailable: 'サーバーが混み合っています。少し待ってからお試しください。',
  network: 'サーバーに接続できません。通信環境を確認してください。',
  busy: '先に送った変更が、まだ終わっていません。今回の内容は送っていません。少し待ってから、もう一度お試しください。',
  session_replaced:
    '変更できませんでした。別のタブで、パスワードが変更されたか、ログインし直されたためです。パスワードが変更されていたら、「現在のパスワード」には新しいほうを入力してください。',
  unexpected: 'サーバーから正しい応答がありません。少し待ってからお試しください。',
};

const GENERAL = '問題が起きました。少し待ってからお試しください。';

/** What to tell the user about an error. */
export function messageFor(error: unknown): string {
  if (!(error instanceof ApiError)) return GENERAL;
  if (error.code === 'too_many_attempts' && error.retryAfter !== null) {
    return `パスワードの誤りが続いたため、一時的に止めています。${waitText(error.retryAfter)}後にお試しください。`;
  }
  return Object.hasOwn(MESSAGES, error.code)
    ? MESSAGES[error.code as keyof typeof MESSAGES]
    : GENERAL;
}

/** Rounded up, so that nobody tries too early. */
function waitText(seconds: number): string {
  return seconds < 60
    ? withUnit(Math.max(seconds, 1), '秒')
    : withUnit(Math.ceil(seconds / 60), '分');
}

/** What a new password makes useless. The administrator alone issues links of both kinds. */
export const linksOf = ({ is_admin }: Account) =>
  is_admin ? '招待リンクと再設定リンク' : '招待リンク';

/** What a new password has made useless. Nothing if there was none. */
export function withdrawnText({ withdrawn_invitations, withdrawn_resets }: PasswordSet): string {
  const kinds = [
    withdrawn_invitations > 0 && `招待リンク ${withUnit(withdrawn_invitations, '件')}`,
    withdrawn_resets > 0 && `再設定リンク ${withUnit(withdrawn_resets, '件')}`,
  ].filter(Boolean);
  return kinds.length === 0
    ? ''
    : `使われていない${kinds.join('と')}を取り消しました。必要なら作り直してください。`;
}
