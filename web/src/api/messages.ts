import { withUnit } from '../format';
import type { Account, PasswordSet } from './client';
import { ApiError, type ClientErrorCode, type ErrorCode } from './errors';
import { PASSWORD_RULE, SHORTEST_PASSWORD } from './passwordRule';

const POSTAL_CODE_LIMIT = `郵便番号の登録と変更は、場所が見つからなかった場合も含めて、${withUnit(24, '時間')}に${withUnit(10, '回')}までです。`;

/** The compiler sees to it that no code of the server is missing. */
const MESSAGES: Record<ErrorCode | ClientErrorCode, string> = {
  invalid_request: '入力内容を確認してください。',
  unauthenticated: 'もう一度ログインしてください。',
  invalid_credentials:
    'ユーザー名またはパスワードが違います。どちらも、大文字と小文字は区別されます。',
  wrong_password: '現在のパスワードが違います。',
  password_too_short: `パスワードは${withUnit(SHORTEST_PASSWORD, '文字')}以上にしてください。`,
  password_too_long: 'パスワードが長すぎます。',
  password_too_simple: PASSWORD_RULE,
  password_invalid_characters:
    '使えない文字が含まれています。使えるのは、半角の英数字と記号だけです。',
  not_owner: 'この操作ができるのは、所有者だけです。',
  not_admin: 'この操作ができるのは、サーバーの管理者だけです。',
  invalid_username: 'ユーザー名に使えるのは、半角の英数字と記号（. _ @ + -）だけです。',
  username_taken:
    'このユーザー名はすでに使われています。大文字と小文字だけが違う名前も使えません。別の名前にしてください。',
  already_member: 'このアカウントでは、すでに見られます。招待リンクは未使用のままです。',
  other_user:
    '別のタブで、ほかのユーザーがログインしました。画面を確認してから、もう一度お試しください。',
  too_many_invitations: `上限の${withUnit(20, '人')}に達しています。新しく招待するには、未使用の招待を取り消してください。住まいの共有では、共有している相手も人数に含みます。`,
  too_many_new_users: `招待で増やせるユーザーは、${withUnit(30, '日間')}に${withUnit(20, '人')}までです。未使用の招待と、あなたを招待した人や同じ人に招待された人の分も、合わせて数えます。日を改めるか、サーバーの管理者に招待を頼んでください。`,
  owner_cannot_leave: '所有者は、共有から抜けられません。',
  invalid_name: `${withUnit('1～50', '文字')}で入力してください。改行や特殊な文字は使えません。`,
  invalid_timezone: 'このタイムゾーンは使えません。',
  invalid_postal_code: `郵便番号は、数字${withUnit(7, '桁')}で入力してください。`,
  unknown_postal_code:
    'この郵便番号の場所が見つかりません。番号が正しい場合は、近くの地域の郵便番号を入力してください。',
  name_taken: '同じ名前の住まいがすでにあります。別の名前にしてください。',
  too_many_sites: `追加できる住まいは${withUnit(10, 'か所')}までです。`,
  too_many_collectors: `認証情報は、一つの住まいにつき${withUnit(10, '件')}までです。使っていないものを失効させてください。`,
  device_changed:
    '途中で機器の状態が変わったため、変更できませんでした。画面を確認してから、もう一度お試しください。',
  device_elsewhere: 'この機器は別の住まいに登録されています。',
  invalid_link: 'このリンクは使えません。',
  forbidden_origin: 'このアドレスからは操作できません。いつものアドレスで開き直してください。',
  not_found: '見つかりません。',
  method_not_allowed: 'この操作はできません。画面を再読み込みしてください。',
  request_too_large: '入力が長すぎます。',
  unsupported_media_type: 'この操作はできません。画面を再読み込みしてください。',
  too_many_attempts:
    'パスワードの間違いが続いたため、一時的に受け付けを停止しています。しばらくしてからお試しください。',
  notifications_not_set_up: 'このサーバーでは、通知を使えません。',
  no_push_service: 'このブラウザでは、通知を使えません。別のブラウザをお試しください。',
  unknown_push_service: 'このブラウザの通知には対応していません。別のブラウザをお試しください。',
  not_subscribed: 'この端末では、通知がオンになっていません。',
  too_many_tests: 'テスト通知は続けて送れません。しばらくしてからお試しください。',
  too_many_postal_codes: `${POSTAL_CODE_LIMIT}しばらくしてからお試しください。`,
  too_many_streams: '開いている画面が多すぎます。使っていないタブやウィンドウを閉じてください。',
  internal: 'サーバーで問題が発生しました。',
  unavailable: 'サーバーが混み合っています。少し待ってからお試しください。',
  network: 'サーバーに接続できません。通信環境を確認してください。',
  busy: '前の変更がまだ終わっていないため、今回の内容は送っていません。少し待ってから、もう一度お試しください。',
  session_replaced:
    '別のタブでパスワードの変更かログインがあったため、変更できませんでした。パスワードが変わっている場合は、「現在のパスワード」に新しいほうを入力してください。',
  unexpected: 'サーバーから正しい応答がありませんでした。少し待ってからお試しください。',
};

const GENERAL = '問題が発生しました。少し待ってからお試しください。';

/** What to tell the user about an error. */
export function messageFor(error: unknown): string {
  if (!(error instanceof ApiError)) return GENERAL;
  if (error.code === 'too_many_attempts' && error.retryAfter !== null) {
    return `パスワードの間違いが続いたため、一時的に受け付けを停止しています。${waitText(error.retryAfter)}後にお試しください。`;
  }
  if (error.code === 'too_many_tests' && error.retryAfter !== null) {
    return `テスト通知は続けて送れません。${waitText(error.retryAfter)}後にお試しください。`;
  }
  if (error.code === 'too_many_postal_codes' && error.retryAfter !== null) {
    return `${POSTAL_CODE_LIMIT}${waitText(error.retryAfter)}後にお試しください。`;
  }
  return Object.hasOwn(MESSAGES, error.code)
    ? MESSAGES[error.code as keyof typeof MESSAGES]
    : GENERAL;
}

/** Rounded up, so that nobody tries too early. */
function waitText(seconds: number): string {
  if (seconds < 60) return withUnit(Math.max(seconds, 1), '秒');
  if (seconds <= 60 * 60) return withUnit(Math.ceil(seconds / 60), '分');
  return withUnit(Math.ceil(seconds / 3600), '時間');
}

/** What a new password makes useless. The administrator alone issues links of both kinds. */
export const linksOf = ({ is_admin }: Account) =>
  is_admin ? '招待リンクと再設定リンク' : '招待リンク';

/** What a new password has made useless. Nothing if there was none. */
export function withdrawnText({ withdrawn_invitations, withdrawn_resets }: PasswordSet): string {
  const kinds = [
    withdrawn_invitations > 0 && `招待リンク${withUnit(withdrawn_invitations, '件')}`,
    withdrawn_resets > 0 && `再設定リンク${withUnit(withdrawn_resets, '件')}`,
  ].filter(Boolean);
  return kinds.length === 0
    ? ''
    : `未使用の${kinds.join('と')}を取り消しました。必要なら作り直してください。`;
}
