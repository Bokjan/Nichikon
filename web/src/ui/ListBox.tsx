import {
  type KeyboardEvent,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { CheckIcon } from '../layout/icons';
import styles from './ListBox.module.css';

export interface Option {
  readonly value: string;
  readonly name: string;
  /** Whether it is no value, but opens something. Going on with Tab is not enough for that. */
  readonly isAction?: boolean;
}

interface Props {
  /** The element with the name of the choice. */
  nameId: string;
  options: readonly Option[];
  value: string;
  onChoose: (value: string) => void;
  /** Of the control, and what the style sheet of its owner has to know about it. */
  className: string | undefined;
  isSet: boolean;
  isField: boolean;
}

/** So far is the list from the control, and from the edges of the window. */
const GAP = 4;
/** Of the list. */
const LONGEST = '18rem';
const PAGE = 10;
/** Keys that follow each other within this time are one text. */
const TYPING_MS = 500;

/**
 * A control that opens a list below it, for the mouse and the keyboard. The focus stays on the control, as with the
 * one of the browser.
 *
 * The list is placed in the window and not in the page, so that no dialog cuts it off.
 */
export function ListBox(props: Props) {
  const { nameId, options, value, onChoose, className, isSet, isField } = props;
  const id = useId();
  const control = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  /** Which option would be chosen now. `null` while the list is closed. */
  const [active, setActive] = useState<number | null>(null);
  const typed = useRef({ text: '', at: 0 });
  const isOpen = active !== null;
  const last = options.length - 1;
  const chosen = Math.max(
    options.findIndex((option) => option.value === value),
    0,
  );
  const close = () => setActive(null);
  const choose = (index: number) => {
    close();
    const next = options[index]?.value;
    if (next !== undefined && next !== value) onChoose(next);
  };

  const closeOutside = useEffectEvent((event: Event) => {
    const { target } = event;
    // What scrolls can be the list itself.
    const isOwn = [list, control].some(
      ({ current }) => target instanceof Node && current?.contains(target),
    );
    if (isOwn) return;
    close();
    // Around a dialog, a press closes only what is on top. See `Sheet`.
    if (event.type === 'pointerdown' && target instanceof HTMLDialogElement) event.preventDefault();
  });
  useLayoutEffect(() => {
    if (!isOpen || !control.current || !list.current) return;
    // The border of a control that is not in a form cannot be seen.
    const { clientLeft: x, clientTop: y } = control.current;
    place(
      list.current,
      control.current.getBoundingClientRect(),
      isField ? { x: 0, y: 0 } : { x, y },
    );
    const outside = (event: Event) => closeOutside(event);
    // When something scrolls, the list would stay where it is while the control goes away.
    const events = ['pointerdown', 'scroll', 'resize'];
    for (const name of events) window.addEventListener(name, outside, true);
    return () => {
      for (const name of events) window.removeEventListener(name, outside, true);
    };
  }, [isOpen, isField]);
  useLayoutEffect(() => {
    const item = active === null ? null : list.current?.children[active];
    if (!list.current || !(item instanceof HTMLElement)) return;
    const { scrollTop, clientHeight } = list.current;
    const [top, bottom] = [item.offsetTop, item.offsetTop + item.offsetHeight];
    if (top < scrollTop) list.current.scrollTop = top;
    else if (bottom > scrollTop + clientHeight) list.current.scrollTop = bottom - clientHeight;
  }, [active]);

  const press = (event: KeyboardEvent) => {
    const { key } = event;
    if (event.ctrlKey || event.metaKey) return;
    if (active !== null && (key === 'Enter' || key === ' ' || key === 'Tab')) {
      if (key === 'Tab' && options[active]?.isAction) close();
      else choose(active);
      // The focus goes on as it would without a list.
      if (key === 'Tab') return;
    } else if (active !== null && key === 'Escape') {
      close();
    } else {
      const from = active ?? chosen;
      const next = {
        // The first of them only opens the list.
        ArrowDown: active === null ? from : from + 1,
        ArrowUp: active === null ? from : from - 1,
        PageDown: active === null ? undefined : from + PAGE,
        PageUp: active === null ? undefined : from - PAGE,
        Home: 0,
        End: last,
        Enter: from,
        ' ': from,
      }[key];
      const index = next ?? startingWith(key, from);
      if (index === null) return;
      setActive(Math.min(Math.max(index, 0), last));
    }
    // The page would scroll, or a dialog around it would close as well.
    event.preventDefault();
    event.stopPropagation();
  };
  /** The option that begins with what has been typed. The same key again goes on to the next one. */
  const startingWith = (key: string, from: number): number | null => {
    if (key.length !== 1) return null;
    const { text: before, at } = typed.current;
    const now = Date.now();
    const text = now - at < TYPING_MS ? before + key : key;
    typed.current = { text, at: now };
    const find = (text: string, first: number) => {
      const places = options.flatMap(({ name }, index) => (name.startsWith(text) ? [index] : []));
      return places.find((index) => index >= first) ?? places[0] ?? null;
    };
    const isRepeated = [...text].every((one) => one === key);
    // 「11」 can also be the month.
    const whole = text === key ? null : find(text, from);
    return whole ?? (isRepeated ? find(key, from + 1) : null);
  };

  const optionId = (index: number) => `${id}option${index}`;
  return (
    <>
      <div
        ref={control}
        role="combobox"
        tabIndex={0}
        className={`${styles.control} ${className}`}
        data-set={isSet || undefined}
        data-open={isOpen || undefined}
        aria-labelledby={nameId}
        aria-haspopup="listbox"
        aria-expanded={isOpen}
        aria-controls={isOpen ? `${id}list` : undefined}
        aria-activedescendant={active === null ? undefined : optionId(active)}
        onClick={() => setActive(isOpen ? null : chosen)}
        onKeyDown={press}
        onBlur={close}
      >
        <span>{options[chosen]?.name}</span>
        {/* As wide as the longest one, so that nothing beside it moves. */}
        {options.map(({ value, name }) => (
          <span key={value} className={styles.room} data-text={name} />
        ))}
      </div>
      {isOpen && (
        // The control does what the keys say.
        <div
          ref={list}
          id={`${id}list`}
          role="listbox"
          aria-labelledby={nameId}
          className={styles.list}
          // The focus would go away from the control.
          onMouseDown={(event) => event.preventDefault()}
        >
          {options.map(({ value: own, name }, index) => (
            // biome-ignore lint/a11y/useKeyWithClickEvents: see above
            // biome-ignore lint/a11y/useFocusableInteractive: `aria-activedescendant` says which one it is
            <div
              key={own}
              id={optionId(index)}
              role="option"
              aria-selected={index === chosen}
              data-active={index === active || undefined}
              // Not when the list moves under a mouse that rests.
              onPointerMove={() => index !== active && setActive(index)}
              onClick={() => choose(index)}
            >
              {name}
              {index === chosen && <CheckIcon />}
            </div>
          ))}
        </div>
      )}
    </>
  );
}

/** Puts the list below the control, or above it if there is more room and it needs that. */
function place(list: HTMLElement, box: DOMRect, unseen: { x: number; y: number }) {
  const { clientWidth, clientHeight } = document.documentElement;
  const [left, right] = [box.left + unseen.x, box.right - unseen.x];
  const [top, bottom] = [box.top + unseen.y - GAP, box.bottom - unseen.y + GAP];
  list.style.maxHeight = LONGEST;
  list.style.minWidth = `${right - left}px`;
  list.style.left = `${Math.max(Math.min(left, clientWidth - GAP - list.offsetWidth), GAP)}px`;
  const [above, below] = [top - GAP, clientHeight - bottom - GAP];
  const isAbove = list.offsetHeight > below && above > below;
  list.style.maxHeight = `min(${LONGEST}, ${isAbove ? above : below}px)`;
  list.style.top = `${isAbove ? top - list.offsetHeight : bottom}px`;
}
