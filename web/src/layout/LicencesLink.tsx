import styles from './Links.module.css';

/** Licence texts of the libraries. Only the build writes this file; `pnpm dev` has none. */
export function LicencesLink() {
  return (
    <a
      href="/licenses.txt"
      target="_blank"
      rel="noreferrer"
      className={`${styles.link} ${styles.small}`}
    >
      ライセンス
    </a>
  );
}
