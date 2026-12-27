import { type FormEvent, type ReactNode, useId, useRef, useState } from 'react';
import { ApiError, type ErrorCode, isTemporary } from '../api/errors';
import { messageFor } from '../api/messages';
import styles from '../ui/Form.module.css';
import ui from '../ui/ui.module.css';
import { useAction } from '../ui/useAction';

export interface FieldFormProps {
  label: string;
  hint?: ReactNode;
  /** What is in the field at first. */
  initial?: string;
  /** Whether it can be left empty. */
  isOptional?: boolean;
  /** For the keyboard of a phone. */
  inputMode?: 'numeric' | undefined;
  /** What was typed, as the server wants it. `null` if it cannot be right. */
  read: (typed: string) => string | null;
  /** What the server says about it if it is wrong. The first one also stands for what `read` does not accept. */
  wrong: readonly [ErrorCode, ...ErrorCode[]];
  /** What the button says, also while it is working. */
  labels: readonly [string, string];
  /** What to add if the server could not be reached, since it may have done it all the same. */
  doubt?: string;
  /** What to say instead of an error, if more is known than the server has said. */
  instead?: ReactNode;
  /** Other fields. */
  children?: ReactNode;
  /** Throws if it fails. */
  save: (value: string, form: FormData) => Promise<void>;
}

/** Asks for one thing. The server decides, but the common mistakes are found here. */
export function FieldForm({
  label,
  hint,
  initial,
  isOptional = false,
  inputMode,
  read,
  wrong,
  labels,
  doubt = '',
  instead,
  children,
  save,
}: FieldFormProps) {
  const { run, isPending, error, setError } = useAction();
  const input = useRef<HTMLInputElement>(null);
  const id = useId();
  const [isInvalid, setInvalid] = useState(false);

  const point = (error: unknown) => {
    const codes: readonly string[] = wrong;
    const isAboutValue = error instanceof ApiError && codes.includes(error.code);
    setInvalid(isAboutValue);
    if (isAboutValue) input.current?.focus();
  };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const value = read(String(form.get('value') ?? ''));
    if (value === null) {
      const error = new ApiError(wrong[0]);
      setError(error);
      point(error);
      return;
    }
    setInvalid(false);
    await run(async () => {
      try {
        await save(value, form);
      } catch (error) {
        point(error);
        throw error;
      }
    });
  };

  return (
    <form className={styles.form} method="post" noValidate onSubmit={submit}>
      <div className={styles.field}>
        <label htmlFor={`${id}value`}>{label}</label>
        <input
          ref={input}
          id={`${id}value`}
          name="value"
          type="text"
          inputMode={inputMode}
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
