import { type ReactNode, useId } from 'react';
import styles from './Section.module.css';
import ui from './ui.module.css';

/** A card with a heading, or without one if it is all that the screen is about. */
export function Section({ title, children }: { title?: string; children: ReactNode }) {
  const id = useId();
  if (title === undefined) return <div className={`${ui.card} ${styles.section}`}>{children}</div>;
  return (
    <section className={`${ui.card} ${styles.section}`} aria-labelledby={id}>
      <h2 id={id} className={styles.title}>
        {title}
      </h2>
      {children}
    </section>
  );
}
