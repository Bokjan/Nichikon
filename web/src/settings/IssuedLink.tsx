import { type ReactNode, useState } from 'react';
import { linkTo } from '../links';
import { JOINER } from '../noBreak';
import form from '../ui/Form.module.css';
import ui from '../ui/ui.module.css';
import { CopyBox } from './CopyBox';
import { isLoopback } from './command';
import styles from './Settings.module.css';

interface Props {
  /** What it is, also for the button: 「招待リンク」. */
  label: string;
  /** Where it leads, and its secret. */
  path: string;
  token: string;
  /** Goes with the link if it is passed on to another application. */
  message: string;
  /** How long it works, and what the other one can do with it. */
  children: ReactNode;
}

/** A link to pass on, right after it has been issued. */
export function IssuedLink({ label, path, token, message, children }: Props) {
  const [problem, setProblem] = useState('');
  const url = linkTo(path, token);
  const send = async () => {
    setProblem('');
    try {
      // Where its lines end is up to the other application, which may not know the character and show it.
      await navigator.share({ text: message.replaceAll(JOINER, ''), url });
    } catch (error) {
      // Not a problem: the user has thought better of it.
      if (error instanceof DOMException && error.name === 'AbortError') return;
      setProblem('ほかのアプリを開けませんでした。リンクをコピーして送ってください。');
    }
  };
  return (
    <div className={styles.other}>
      <CopyBox label={label} text={url}>
        {/* Missing in some browsers, and everywhere over plain HTTP. */}
        {'share' in navigator && (
          <>
            <button
              type="button"
              className={`${ui.action} ${form.submit}`}
              onClick={() => void send()}
            >
              ほかのアプリで送る…
            </button>
            <span role="status">{problem}</span>
          </>
        )}
      </CopyBox>
      {children}
      <p className={styles.important}>
        リンクを知っていれば誰でも使えるため、本人だけに送ってください。この画面を離れると、もう表示できません。
      </p>
      {isLoopback(window.location.origin) && (
        <p>
          いま開いているアドレスは、このコンピューターでしか使えません。ほかの端末で使うリンクは、その端末からも開けるアドレスでこの画面を開いて、作り直してください。
        </p>
      )}
    </div>
  );
}
