import { ApiError, type ClientErrorCode, type ErrorCode } from './errors';

/** The server has the same rule, which decides (`crates/server/src/accounts.rs`). */
export const SHORTEST_PASSWORD = 10;

/** The compiler sees to it that no code of the server is missing. */
const MESSAGES: Record<ErrorCode | ClientErrorCode, string> = {
  invalid_request: '入力内容を確認してください。',
  unauthenticated: 'もう一度ログインしてください。',
  invalid_credentials: 'ユーザー名またはパスワードが違います。',
  wrong_password: '現在のパスワードが違います。',
  password_too_short: `パスワードは ${SHORTEST_PASSWORD} 文字以上にしてください。`,
  password_too_long: 'パスワードが長すぎます。短くしてください。',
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
  return seconds < 60 ? `${Math.max(seconds, 1)} 秒` : `${Math.ceil(seconds / 60)} 分`;
}
