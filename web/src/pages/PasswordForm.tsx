import { type FormEvent, type InputHTMLAttributes, type ReactNode, useId, useState } from 'react';
import { ApiError, type ErrorCode, isTemporary } from '../api/errors';
import { messageFor } from '../api/messages';
import {
  explainPassword,
  judgePassword,
  PASSWORD_RULE,
  PASSWORD_RULES_ATTRIBUTE,
  SHORTEST_PASSWORD,
} from '../api/passwordRule';
import styles from '../ui/Form.module.css';
import ui from '../ui/ui.module.css';
import { passwordField, ShowPasswords } from './ShowPasswords';

declare module 'react' {
  interface InputHTMLAttributes<T> {
    /** Tells password managers what a new password has to be like. React passes it on as it is. */
    passwordrules?: string;
  }
}

type FieldName = 'username' | 'current' | 'next' | 'repeated';

interface Problem {
  text: string;
  /** Where to correct it. */
  field?: FieldName | undefined;
}

interface Props {
  /** Whose password it is. Without one, it is for a new account, and the form asks for the name as well. */
  username?: string;
  /** Asks for the present password as well. */
  needsCurrent?: boolean;
  /** What the button says, also while it is working. */
  labels: readonly [string, string];
  /** What to add if the server could not be reached, since it may have done it all the same. */
  doubt: string;
  /** Throws if it fails. */
  save: (next: string, current: string, username: string) => Promise<void>;
}

/** What the server can say about a new password. */
type PasswordCode = Extract<ErrorCode, `password_${string}`>;

type OtherCode = 'wrong_password' | 'session_replaced' | 'invalid_username' | 'username_taken';

/** The fields to which an error refers. The compiler sees to it that no {@link PasswordCode} is missing. */
const FIELDS: Partial<Record<string, FieldName>> = {
  wrong_password: 'current',
  session_replaced: 'current',
  password_too_short: 'next',
  password_too_long: 'next',
  password_too_simple: 'next',
  password_invalid_characters: 'next',
  invalid_username: 'username',
  username_taken: 'username',
} satisfies Record<PasswordCode | OtherCode, FieldName>;

/** As `is_username` in `crates/server/src/accounts.rs`. */
const USERNAME = /^[a-z0-9._@+-]{1,254}$/i;

/** No `maxLength`: it would cut off what is pasted without a word. */
const newPassword = {
  autoComplete: 'new-password',
  minLength: SHORTEST_PASSWORD,
  passwordrules: PASSWORD_RULES_ATTRIBUTE,
};

/**
 * Sets a new password. It is asked for twice: nobody can have a forgotten one sent to them, so a slip that
 * nobody has seen would cost a visit to the administrator.
 */
export function PasswordForm({ username, needsCurrent, labels, doubt, save }: Props) {
  const [problem, setProblem] = useState<Problem | null>(null);
  const [isPending, setPending] = useState(false);
  const [isShown, setShown] = useState(false);
  const errorId = useId();
  const password = username === undefined ? 'パスワード' : '新しいパスワード';

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    // A second Enter can come before the button is disabled.
    if (isPending) return;
    const form = event.currentTarget;
    const value = (name: FieldName) => String(new FormData(form).get(name) ?? '');
    const report = (problem: Problem) => {
      setProblem(problem);
      if (!problem.field) return;
      // Ready for the next attempt, which replaces the wrong one.
      const input = form.elements.namedItem(problem.field) as HTMLInputElement;
      input.focus();
      input.select();
    };
    // A space at the end comes from the suggestions of a keyboard.
    const name = username ?? value('username').trim();
    if (!USERNAME.test(name)) {
      const code = 'invalid_username';
      const text = name === '' ? 'ユーザー名を入力してください。' : messageFor(new ApiError(code));
      report({ text, field: 'username' });
      return;
    }
    // Not left to the server, where it would count as a wrong one.
    if (needsCurrent && value('current') === '') {
      report({ text: '現在のパスワードを入力してください。', field: 'current' });
      return;
    }
    const next = value('next');
    const code = judgePassword(next);
    if (code !== null) {
      const text = explainPassword(code, next) ?? messageFor(new ApiError(code));
      report({ text, field: 'next' });
      return;
    }
    if (next !== value('repeated')) {
      report({ text: '確認用のパスワードが一致しません。', field: 'repeated' });
      return;
    }
    setPending(true);
    setProblem(null);
    try {
      await save(next, value('current'), name);
    } catch (error) {
      const text = messageFor(error) + (isTemporary(error) ? doubt : '');
      const field = error instanceof ApiError ? FIELDS[error.code] : undefined;
      report({ text, field });
    } finally {
      setPending(false);
    }
  };

  const field = (
    name: FieldName,
    label: string,
    attributes: InputHTMLAttributes<HTMLInputElement>,
    hint?: ReactNode,
  ) => {
    const isInvalid = problem?.field === name;
    return (
      <div className={styles.field}>
        <label htmlFor={errorId + name}>{label}</label>
        <input
          id={errorId + name}
          name={name}
          aria-invalid={isInvalid}
          aria-describedby={
            [hint && `${errorId}${name}-hint`, isInvalid && errorId].filter(Boolean).join(' ') ||
            undefined
          }
          {...passwordField(isShown)}
          {...attributes}
        />
        {hint && (
          <p id={`${errorId}${name}-hint`} className={styles.hint}>
            {hint}
          </p>
        )}
      </div>
    );
  };

  return (
    // The method only matters if the script fails: a password must not get into the address. The browser
    // does not check the fields, because `minlength` would then have it say something else than we do.
    <form className={styles.form} method="post" noValidate onSubmit={submit}>
      {username === undefined ? (
        field(
          'username',
          'ユーザー名',
          { ...passwordField(true), autoComplete: 'username' },
          '半角の英数字と記号（. _ @ + -）が使えます。大文字と小文字は区別されます。',
        )
      ) : (
        <label className={styles.field}>
          ユーザー名
          <input name="username" type="text" autoComplete="username" value={username} readOnly />
        </label>
      )}
      {needsCurrent && field('current', '現在のパスワード', { autoComplete: 'current-password' })}
      {field('next', password, newPassword, PASSWORD_RULE)}
      {field('repeated', `${password}（確認）`, newPassword)}
      <ShowPasswords isShown={isShown} onChange={setShown} />
      <div>
        {/* Always there, because screen readers only notice changes inside of it. */}
        <div id={errorId} role="alert" className={styles.error}>
          {problem && <p>{problem.text}</p>}
        </div>
        <button
          type="submit"
          className={`${ui.action} ${ui.primary} ${styles.submit}`}
          disabled={isPending}
        >
          {labels[isPending ? 1 : 0]}
        </button>
      </div>
    </form>
  );
}
