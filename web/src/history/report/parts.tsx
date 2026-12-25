import type { ReactNode } from 'react';
import { NONE } from '../../format';
import facts from './Facts.module.css';
import styles from './Report.module.css';

/** What has to be known about something, written out below it: on paper, nothing can be unfolded. */
export const NotesBelow = ({ notes, sign }: { notes: readonly string[]; sign: string }) =>
  notes.map((note) => (
    <p key={note} className={styles.note}>
      <span aria-hidden="true">{sign}</span>
      {note}
    </p>
  ));

interface FactProps {
  name: string;
  /** `null` if it is not known. */
  value: string | null;
  children?: ReactNode;
}

/** A value with its name, and what belongs to it. */
export const Fact = ({ name, value, children }: FactProps) => (
  <div>
    <dt>{name}</dt>
    <dd>
      <strong>{value ?? NONE}</strong>
      {children && <span className={facts.about}>{children}</span>}
    </dd>
  </div>
);
