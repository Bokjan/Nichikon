import { Link } from 'react-router';
import { Heading } from './Heading';
import styles from './Message.module.css';

interface Action {
  label: string;
  /** What to do, or where to go. */
  run: (() => void) | string;
}

interface Props {
  title: string;
  text: string;
  action?: Action;
  secondAction?: Action;
}

/** Says what is wrong and what can be done about it. */
export function Message({ title, text, action, secondAction }: Props) {
  return (
    <div className={styles.message}>
      <Heading title={title} className={styles.title} />
      <p>{text}</p>
      {action && (
        <p className={styles.actions}>
          <ActionButton {...action} />
          {secondAction && <ActionButton {...secondAction} />}
        </p>
      )}
    </div>
  );
}

function ActionButton({ label, run }: Action) {
  return typeof run === 'string' ? (
    <Link to={run} className={styles.action}>
      {label}
    </Link>
  ) : (
    <button type="button" className={styles.action} onClick={run}>
      {label}
    </button>
  );
}

/** Appears only after a moment, so that nothing flickers when the answer is quick. */
export function Waiting({ text = '読み込んでいます…' }: { text?: string }) {
  return (
    <p role="status" className={styles.waiting}>
      {text}
    </p>
  );
}
