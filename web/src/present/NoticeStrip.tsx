import { useState } from 'react';
import { Link } from 'react-router';
import type { Site } from '../api/client';
import { withUnit } from '../format';
import { ChevronRightIcon, WarningIcon } from '../layout/icons';
import { Sheet } from '../layout/Sheet';
import { Notice, type NoticeProps, Title } from './Notice';
import styles from './NoticeStrip.module.css';

interface Props {
  /** All that there can be, always in the same order, with what matters most first. */
  notices: readonly NoticeProps[];
  site: Site;
}

/**
 * The notices on a phone, in one line above the bar at the bottom. They can be there for hours, and as bands they would
 * push the values off the screen. A touch shows all of them.
 *
 * Like the bands it is always in the document, and says everything to screen readers when it appears.
 */
export function NoticeStrip({ notices, site }: Props) {
  const [isOpen, setOpen] = useState(false);
  const shown = notices.filter(({ text }) => text !== null);
  const [first] = shown;
  const others = shown.length - 1;
  return (
    <div className={first ? `${styles.strip} ${styles[first.kind]}` : styles.absent}>
      {first && <WarningIcon />}
      <div className={styles.texts}>
        {notices.map(({ text, asOf }, index) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: each kind of notice always has the same place
            key={index}
            role="status"
            className={notices[index] === first ? undefined : styles.unseen}
          >
            {text && (
              <>
                <Title text={text} asOf={asOf} />
                {text.advice && <p className={styles.unseen}>{text.advice}</p>}
              </>
            )}
          </div>
        ))}
      </div>
      {others > 0 && <span className={styles.others}>ほか{withUnit(others, '件')}</span>}
      {first && (
        <Sheet
          title="お知らせ"
          buttonLabel="お知らせを開く"
          button={<ChevronRightIcon />}
          buttonClassName={styles.button}
          onToggle={setOpen}
        >
          {(close) =>
            isOpen && (
              <div className={styles.list}>
                {shown.map((notice) => (
                  <Notice key={notice.text?.title} {...notice} isTold />
                ))}
                <Link to={`/sites/${site.id}/notices`} className={styles.more} onClick={close}>
                  これまでのお知らせを見る
                  <ChevronRightIcon />
                </Link>
              </div>
            )
          }
        </Sheet>
      )}
    </div>
  );
}
