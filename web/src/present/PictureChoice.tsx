import { CheckIcon, PictureIcon } from '../layout/icons';
import { Sheet } from '../layout/Sheet';
import ui from '../ui/ui.module.css';
import styles from './PictureChoice.module.css';
import { PICTURES } from './pictures';
import { choosePicture, type Instead, loadPictures, type ShownPicture } from './usePicture';

const NAME = '図を切り替える';

/** Why the picture with the tick is not the one that is shown. On paper there is no list, and a mistake is ours. */
const REASONS: Readonly<Partial<Record<Instead, string>>> = {
  failed: `読み込めないため、「${PICTURES[0].name}」を表示しています。自動でもう一度試します。`,
  colors: `この端末のコントラストの設定に合わせて、「${PICTURES[0].name}」を表示しています。`,
};

/** A small button that leads to the pictures of the flows, one of which is shown. */
export function PictureChoice({ chosen, shown, instead }: ShownPicture) {
  return (
    <div className={styles.place} data-raised={shown.isBehindTitle}>
      <Sheet
        title="図の切り替え"
        buttonLabel={NAME}
        button={
          <>
            <PictureIcon />
            <span className={`${ui.tip} ${styles.tip}`} aria-hidden="true">
              {NAME}
            </span>
          </>
        }
        buttonClassName={`${ui.button} ${styles.button}`}
        onToggle={(isOpen) => isOpen && loadPictures()}
      >
        {(close) => (
          <>
            <ul className={styles.list}>
              {PICTURES.map((picture) => (
                <li key={picture.id}>
                  <button
                    type="button"
                    className={styles.choice}
                    aria-pressed={picture === chosen}
                    data-start={picture === chosen || undefined}
                    onClick={() => {
                      choosePicture(picture);
                      close();
                    }}
                  >
                    <svg className={styles.sketch} viewBox="0 0 64 48" aria-hidden="true">
                      {picture.sketch}
                    </svg>
                    <span>
                      <span className={styles.name}>{picture.name}</span>
                      <span className={styles.about}>{picture.about}</span>
                      {picture === chosen && instead !== null && REASONS[instead] && (
                        <span className={styles.instead}>{REASONS[instead]}</span>
                      )}
                    </span>
                    <span className={styles.check}>
                      <CheckIcon />
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            <p className={styles.note}>ほかの端末の表示は変わりません。</p>
          </>
        )}
      </Sheet>
    </div>
  );
}
