import { CheckIcon, PictureIcon } from '../layout/icons';
import { Sheet } from '../layout/Sheet';
import ui from '../ui/ui.module.css';
import styles from './PictureChoice.module.css';
import { PICTURES } from './pictures';
import { choosePicture, loadPictures, usePicture } from './usePicture';

/** A small button that leads to the pictures of the flows, one of which is shown. */
export function PictureChoice() {
  const chosen = usePicture();
  return (
    <div className={styles.place} data-raised={chosen.isBehindTitle}>
      <Sheet
        title="図の切り替え"
        buttonLabel="図を切り替える"
        button={<PictureIcon />}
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
                    </span>
                    <span className={styles.check}>
                      <CheckIcon />
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            <p className={styles.note}>このブラウザーでの表示だけが変わります。</p>
          </>
        )}
      </Sheet>
    </div>
  );
}
