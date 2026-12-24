import { useEffect, useRef, useState } from 'react';
import styles from './Settings.module.css';

/** What has just been done. The number makes the same thing done twice a new one, and the word tells it from
 * the numbers of others beside it. */
export function useDone() {
  const [done, setDone] = useState({ text: '', count: 0 });
  const say = (text: string) => setDone(({ count }) => ({ text, count: count + 1 }));
  return { done: <Done key={`done-${done.count}`} text={done.text} />, say };
}

/** Gets the focus, since what was used for it may be gone. Screen readers then read it. */
function Done({ text }: { text: string }) {
  const message = useRef<HTMLParagraphElement>(null);
  useEffect(() => message.current?.focus(), []);
  if (!text) return null;
  return (
    <p ref={message} tabIndex={-1} className={styles.done}>
      {text}
    </p>
  );
}
