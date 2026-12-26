import { type ReactNode, useEffect, useRef } from 'react';
import { Link, useLocation } from 'react-router';
import { ChevronRightIcon } from '../layout/icons';
import styles from './Rows.module.css';
import ui from './ui.module.css';
import { from, useBefore } from './visited';

interface GroupProps {
  /** Above the card, where the rows do not say themselves what they have in common. */
  title?: string;
  /** Of the title. */
  level?: 2 | 3;
  children: ReactNode;
}

/** Rows in one card. Its children are {@link LinkRow}, {@link FactRow} or `<li>`. */
export function Group({ title, level = 2, children }: GroupProps) {
  const Title = `h${level}` as const;
  const list = <ul className={`${ui.card} ${ui.group}`}>{children}</ul>;
  if (title === undefined) return list;
  return (
    <section aria-label={title}>
      <Title className={styles.title}>{title}</Title>
      {list}
    </section>
  );
}

interface FactProps {
  label: string;
  /** What is set at present. Nothing as long as it is not known. */
  value?: ReactNode;
  /** Below the name, in small letters. */
  remark?: ReactNode;
}

/** Something that cannot be changed here. */
export function FactRow(props: FactProps) {
  return (
    <li>
      <div className={`${ui.row} ${styles.fact}`}>
        <Content {...props} />
      </div>
    </li>
  );
}

/** Shows what is set, and leads to where it is changed. Gets the focus back when the user returns from there. */
export function LinkRow({ to, ...content }: FactProps & { to: string }) {
  const link = useRef<HTMLAnchorElement>(null);
  const { pathname } = useLocation();
  const isReturn = useBefore() === to;
  // Only when the screen appears, and only instead of its heading: a message of what has just been done is
  // more important.
  // biome-ignore lint/correctness/useExhaustiveDependencies: see above
  useEffect(() => {
    const isFree = document.activeElement?.matches('body, h1') ?? true;
    if (isReturn && isFree) link.current?.focus();
  }, []);
  return (
    <li>
      <Link ref={link} to={to} state={from(pathname)} className={ui.row}>
        <Content {...content} />
        <ChevronRightIcon />
      </Link>
    </li>
  );
}

function Content({ label, value, remark }: FactProps) {
  return (
    <span className={styles.content}>
      <span>
        {label}
        {remark && <span className={styles.remark}> {remark}</span>}
      </span>{' '}
      {value && <span className={styles.value}>{value}</span>}
    </span>
  );
}
