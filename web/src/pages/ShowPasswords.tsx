import styles from '../ui/Form.module.css';

interface Props {
  isShown: boolean;
  onChange: (isShown: boolean) => void;
}

/** Shows what has been typed into all password fields of a form. */
export function ShowPasswords({ isShown, onChange }: Props) {
  return (
    <label className={styles.show}>
      <input
        type="checkbox"
        checked={isShown}
        onChange={(event) => onChange(event.currentTarget.checked)}
      />
      パスワードを表示する
    </label>
  );
}

/**
 * What every password field needs while its content is shown. Above all, no browser may send it to a
 * service that checks the spelling.
 */
export const passwordField = (isShown: boolean) => ({
  type: isShown ? 'text' : 'password',
  autoCapitalize: 'none',
  autoCorrect: 'off',
  spellCheck: false,
  required: true,
});
