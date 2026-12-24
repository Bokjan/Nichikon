import { type FormEvent, type ReactNode, useId, useRef, useState } from 'react';
import { ApiError, type ErrorCode, isTemporary } from '../api/errors';
import { messageFor } from '../api/messages';
import styles from '../pages/Form.module.css';
import ui from '../ui/ui.module.css';
import { useAction } from './useAction';

/** As `MAX_NAME_CHARS` in `crates/server/src/accounts.rs`. */
export const LONGEST_NAME = 50;

interface Props {
  label: string;
  hint?: ReactNode;
  /** What is in the field at first. */
  initial?: string;
  /** Whether it can be left empty. */
  isOptional?: boolean;
  /** What the button says, also while it is working. */
  labels: readonly [string, string];
  /** What to add if the server could not be reached, since it may have done it all the same. */
  doubt?: string;
  /** What to say instead of an error, if more is known than the server has said. */
  instead?: ReactNode;
  /** Other fields. */
  children?: ReactNode;
  /** Throws if it fails. */
  save: (name: string, form: FormData) => Promise<void>;
}

/** Asks for the name of something, or for a note about it. The server decides, but the common mistakes are found here. */
export function NameForm({
  label,
  hint,
  initial,
  isOptional = false,
  labels,
  doubt = '',
  instead,
  children,
  save,
}: Props) {
  const { run, isPending, error, setError } = useAction();
  const input = useRef<HTMLInputElement>(null);
  const id = useId();
  const [isInvalid, setInvalid] = useState(false);

  const point = (error: unknown) => {
    const codes: (string | undefined)[] = ['invalid_name', 'name_taken'] satisfies ErrorCode[];
    const isAboutName = error instanceof ApiError && codes.includes(error.code);
    setInvalid(isAboutName);
    if (isAboutName) input.current?.focus();
  };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const name = String(form.get('name') ?? '').trim();
    if ((name === '' && !isOptional) || [...name].length > LONGEST_NAME) {
      const error = new ApiError('invalid_name');
      setError(error);
      point(error);
      return;
    }
    setInvalid(false);
    await run(async () => {
      try {
        await save(name, form);
      } catch (error) {
        point(error);
        throw error;
      }
    });
  };

  return (
    <form className={styles.form} method="post" noValidate onSubmit={submit}>
      <div className={styles.field}>
        <label htmlFor={`${id}name`}>{label}</label>
        <input
          ref={input}
          id={`${id}name`}
          name="name"
          type="text"
          defaultValue={initial}
          autoComplete="off"
          required={!isOptional}
          aria-invalid={isInvalid}
          aria-describedby={
            [hint && `${id}hint`, isInvalid && `${id}error`].filter(Boolean).join(' ') || undefined
          }
        />
        {hint && (
          <p id={`${id}hint`} className={styles.hint}>
            {hint}
          </p>
        )}
      </div>
      {children}
      <div>
        {/* Always there, because screen readers only notice changes inside of it. */}
        <div id={`${id}error`} role="alert" className={styles.error}>
          {error !== null &&
            (instead ?? (
              <p>
                {messageFor(error)}
                {isTemporary(error) && doubt}
              </p>
            ))}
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
