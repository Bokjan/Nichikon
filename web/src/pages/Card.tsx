import type { ReactNode } from 'react';
import { APP_NAME } from '../name';
import { Heading } from '../ui/Heading';
import ui from '../ui/ui.module.css';
import styles from './Card.module.css';

interface Props {
  title: string;
  /** What the app is, for those who see its name for the first time. */
  about?: string;
  children: ReactNode;
}

/** A screen of its own, without the frame of those after the login. */
export function Card({ title, about, children }: Props) {
  return (
    <main className={styles.page}>
      <div className={styles.content}>
        <div className={styles.brand}>
          <img src="/icon.svg" alt="" width="44" height="44" className={ui.icon} />
          <div>
            <p className={styles.name}>{APP_NAME}</p>
            {about && <p className={styles.about}>{about}</p>}
          </div>
        </div>
        <div className={`${ui.card} ${styles.card}`}>
          <Heading title={title} className={styles.title} />
          {children}
        </div>
      </div>
    </main>
  );
}
