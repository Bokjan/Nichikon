import {
  type FocusEvent,
  type KeyboardEvent,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import type { Site } from '../api/client';
import { person } from '../format';
import { ChooseIcon, HouseIcon } from './icons';
import styles from './Sidebar.module.css';
import { SiteLinks } from './SiteLinks';
import { isAmbiguous } from './sites';
import { Words } from './Words';

interface Props {
  sites: readonly Site[];
  /** None if there is no home at the address. */
  site: Site | undefined;
}

/**
 * The chosen home, as the heading of its screens in the menu. A press opens a list of all of them, which are links as
 * everywhere else. It lies above the page, so that nothing moves.
 */
export function HomeSwitcher({ sites, site }: Props) {
  const [isOpen, setIsOpen] = useState(false);
  const place = useRef<HTMLElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const listId = useId();
  const links = () => [...(list.current?.querySelectorAll('a') ?? [])];

  // biome-ignore lint/correctness/useExhaustiveDependencies: only when it opens
  useLayoutEffect(() => {
    if (!isOpen) return;
    const all = links();
    (all.find((link) => link.hasAttribute('aria-current')) ?? all[0])?.focus();
  }, [isOpen]);
  useEffect(() => {
    if (!isOpen) return;
    const closeOutside = ({ target }: Event) => {
      if (!(target instanceof Node && place.current?.contains(target))) setIsOpen(false);
    };
    // A tablet that is turned can lose the menu altogether.
    const events = ['pointerdown', 'resize'];
    for (const name of events) window.addEventListener(name, closeOutside, true);
    return () => {
      for (const name of events) window.removeEventListener(name, closeOutside, true);
    };
  }, [isOpen]);

  /** The focus would go with the list. When another home is shown, its heading takes it from here. */
  const close = () => {
    setIsOpen(false);
    button.current?.focus();
  };
  const press = (event: KeyboardEvent) => {
    if (!isOpen) return;
    const all = links();
    const index = all.indexOf(document.activeElement as HTMLAnchorElement);
    if (event.key === 'Escape') close();
    else if (event.key === 'ArrowDown') all[Math.min(index + 1, all.length - 1)]?.focus();
    else if (event.key === 'ArrowUp') all[Math.max(index - 1, 0)]?.focus();
    else return;
    // The page would scroll.
    event.preventDefault();
  };
  const leave = ({ relatedTarget }: FocusEvent) => {
    // Without a target, something was pressed that takes no focus, or it is another window that has it now.
    if (relatedTarget && !place.current?.contains(relatedTarget)) setIsOpen(false);
  };

  const whose =
    site?.shared_by && isAmbiguous(site, sites) ? `${person(site.shared_by)}の住まい` : '住まい';
  return (
    <nav ref={place} aria-label="住まい" onKeyDown={press} onBlur={leave}>
      <h2 className={styles.heading}>
        <button
          ref={button}
          type="button"
          className={`${styles.row} ${styles.home}`}
          aria-expanded={isOpen}
          aria-controls={isOpen ? listId : undefined}
          onClick={() => setIsOpen(!isOpen)}
        >
          <span className={styles.lead}>
            <HouseIcon />
          </span>
          <Words tip={site?.name ?? '住まいを選ぶ'}>
            <span className={styles.over}>
              <span className={styles.whose}>{whose}</span>
              <ChooseIcon />
            </span>{' '}
            <span className={styles.name} title={site?.name}>
              {site?.name ?? '住まいを選ぶ'}
            </span>
          </Words>
        </button>
      </h2>
      {isOpen && (
        <div ref={list} id={listId} className={styles.homes}>
          <SiteLinks sites={sites} chosen={site} isMenu onSelect={close} />
        </div>
      )}
    </nav>
  );
}
