import { type ReactNode, useId, useRef, useState } from 'react';
import entry from '../ui/Entry.module.css';
import form from '../ui/Form.module.css';
import ui from '../ui/ui.module.css';
import { copyText } from './copy';
import styles from './Settings.module.css';

interface Props {
  /** What it is, also for the button: 「コマンド」. */
  label: string;
  text: string;
  /** Another button, and what to say beside it. */
  children?: ReactNode;
}

/** A text to copy, with a button or by hand. */
export function CopyBox({ label, text, children }: Props) {
  const code = useRef<HTMLElement>(null);
  const labelId = useId();
  const [result, setResult] = useState('');
  const copy = async () => {
    if (!code.current) return;
    const isCopied = await copyText(code.current);
    setResult(isCopied ? 'コピーしました。' : '選択しました。このままコピーしてください。');
  };
  return (
    <div className={styles.copy}>
      <p id={labelId} className={styles.copyLabel}>
        {label}
      </p>
      <pre className={styles.code}>
        <code ref={code}>{text}</code>
      </pre>
      <div className={children ? styles.pair : entry.row}>
        <button
          type="button"
          className={children ? `${ui.action} ${form.submit}` : ui.action}
          onClick={() => void copy()}
        >
          {label}をコピー
        </button>
        <span role="status">{result}</span>
        {children}
      </div>
    </div>
  );
}
