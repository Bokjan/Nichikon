import { useId } from 'react';
import { Notice, type NoticeProps } from '../present/Notice';
import ui from '../ui/ui.module.css';
import styles from './Notices.module.css';

interface Props {
  notices: readonly NoticeProps[];
  /** What to say if none of them has anything to say. */
  calm: string;
}

/** What goes on, in the same words as on 「現在」. */
export function Now({ notices, calm }: Props) {
  const id = useId();
  const isCalm = notices.every(({ text }) => text === null);
  return (
    <section aria-labelledby={id} className={styles.part}>
      <h2 id={id} className={styles.title}>
        今
      </h2>
      {notices.map((notice, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: each kind of notice always has the same place
        <Notice key={index} {...notice} />
      ))}
      {isCalm && <p className={ui.card}>{calm}</p>}
    </section>
  );
}
