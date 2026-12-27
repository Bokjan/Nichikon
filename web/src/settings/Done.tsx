import { useEffect, useRef, useState } from 'react';
import styles from '../ui/Entry.module.css';

/**
 * What has just been done. The number makes the same thing done twice a new one, and the word tells it from
 * the numbers of others beside it.
 *
 * `isGone` says whether what was issued last cannot be used any more. Then a message of `sayIssued` goes as
 * well, since it asks for something to be done with it.
 */
export function useDone(isGone = false) {
  const [done, setDone] = useState({ text: '', count: 0, isIssued: false });
  const show = (text: string, isIssued: boolean) =>
    setDone(({ count }) => ({ text, count: count + 1, isIssued }));
  const text = isGone && done.isIssued ? '' : done.text;
  return {
    done: <Done key={`done-${done.count}`} text={text} />,
    say: (text: string) => show(text, false),
    sayIssued: (text: string) => show(text, true),
  };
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
