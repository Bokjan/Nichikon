import styles from './Initial.module.css';

/** The first letter of the name of the user, in place of a picture. */
export function Initial({ username }: { username: string }) {
  const [initial] = username;
  return (
    <span className={styles.initial} aria-hidden="true">
      {initial?.toUpperCase()}
    </span>
  );
}
