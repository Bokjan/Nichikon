import type { ReactNode } from 'react';
import { ChevronDownIcon } from '../layout/icons';
import styles from './Notes.module.css';

interface Props {
  notes: readonly string[];
  /** What several of them have in common. */
  summary: ReactNode;
  /** Before each of them, if the same is beside what it is about. */
  sign?: string;
}

/**
 * What has to be known to read some values right. A single note is just there. Several of them would push away
 * what they are about: one line says what they have in common, and the rest is behind it.
 */
export function Notes({ notes, summary, sign = '' }: Props) {
  const [first] = notes;
  if (first === undefined) return null;
  const mark = sign && <span aria-hidden="true">{sign}</span>;
  if (notes.length === 1) {
    return (
      <p className={styles.note}>
        {mark}
        {first}
      </p>
    );
  }
  return (
    <details className={styles.notes}>
      <summary>
        <span>
          {mark}
          {summary}
        </span>
        <ChevronDownIcon />
      </summary>
      <ul>
        {notes.map((note) => (
          <li key={note}>{note}</li>
        ))}
      </ul>
    </details>
  );
}
