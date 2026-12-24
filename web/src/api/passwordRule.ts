import { withUnit } from '../format';
import type { ErrorCode } from './errors';

/*
 * The rule for new passwords, to say what is missing before anything is sent. The server has the same
 * one, which decides (`check_password` in `crates/server/src/accounts.rs`). The tests of both use the
 * examples in `crates/server/tests/passwords.json`.
 */

export const SHORTEST_PASSWORD = 8;
export const LONGEST_PASSWORD = 1024;
const FEWEST_KINDS = 3;

/** Between `!` and `~` are all letters, digits and symbols of ASCII, and nothing else. */
const ALLOWED = /^[!-~]*$/;

const KINDS: readonly (readonly [name: string, pattern: RegExp])[] = [
  ['大文字', /[A-Z]/],
  ['小文字', /[a-z]/],
  ['数字', /[0-9]/],
  ['記号', /[^A-Za-z0-9]/],
];

/** For the user, before anything is typed. */
export const PASSWORD_RULE = `${withUnit(SHORTEST_PASSWORD, '文字')}以上で、大文字・小文字・数字・記号のうち ${withUnit(FEWEST_KINDS, '種類')}以上を使ってください。`;

/**
 * For the generators of browsers. More than is needed, since they only know what is required and not a
 * choice. Its format is that of Apple, which others have taken over.
 */
export const PASSWORD_RULES_ATTRIBUTE = `minlength: ${SHORTEST_PASSWORD}; required: lower; required: upper; required: digit; allowed: [-];`;

/** Why a password cannot be a new one. `null` if it can. */
export function judgePassword(password: string): ErrorCode | null {
  if (!ALLOWED.test(password)) return 'password_invalid_characters';
  if (password.length < SHORTEST_PASSWORD) return 'password_too_short';
  if (password.length > LONGEST_PASSWORD) return 'password_too_long';
  if (KINDS.length - missingKinds(password).length < FEWEST_KINDS) return 'password_too_simple';
  return null;
}

function missingKinds(password: string): string[] {
  return KINDS.filter(([, pattern]) => !pattern.test(password)).map(([name]) => name);
}

/** Says what is wrong with a password that has been judged so. `null` if there is no more to say. */
export function explainPassword(code: ErrorCode, password: string): string | null {
  // One at the end can neither be seen nor guessed, after a password has been pasted.
  if (code === 'password_invalid_characters' && /\s/.test(password)) {
    return 'スペース（空白）が含まれています。スペースは使えません。';
  }
  if (code === 'password_too_simple') {
    const missing = missingKinds(password);
    const count = FEWEST_KINDS - (KINDS.length - missing.length);
    const kinds =
      count === 1 ? missing.join('か') : `${missing.join('・')}のうち ${withUnit(count, '種類')}`;
    return `あと ${withUnit(count, '種類')}必要です。${kinds}を加えてください。`;
  }
  return null;
}
