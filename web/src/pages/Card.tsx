import type { ReactNode } from 'react';
import styles from './Card.module.css';
import { Heading } from './Heading';

/** A screen of its own, without the frame of those after the login. */
export function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <main className={styles.page}>
      <div className={styles.card}>
        <p className={styles.brand}>
          <img src="/icon.svg" alt="" width="40" height="40" />
          Nichikon
        </p>
        <Heading title={title} className={styles.title} />
        {children}
      </div>
    </main>
  );
}
