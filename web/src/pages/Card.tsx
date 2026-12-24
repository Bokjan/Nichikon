import type { ReactNode } from 'react';
import ui from '../ui/ui.module.css';
import styles from './Card.module.css';
import { Heading } from './Heading';

/** A screen of its own, without the frame of those after the login. */
export function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <main className={styles.page}>
      <div className={styles.content}>
        <p className={styles.brand}>
          <img src="/icon.svg" alt="" width="40" height="40" className={ui.icon} />
          Nichikon
        </p>
        <div className={`${ui.card} ${styles.card}`}>
          <Heading title={title} className={styles.title} />
          {children}
        </div>
      </div>
    </main>
  );
}
