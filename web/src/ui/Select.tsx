import { useId } from 'react';
import { ChevronDownIcon } from '../layout/icons';
import { ListBox } from './ListBox';
import styles from './Select.module.css';
import { useMouse } from './useMouse';

interface Props {
  name: string;
  /** The first one is the usual one. */
  options: readonly { readonly value: string; readonly name: string }[];
  value: string;
  onChoose: (value: string) => void;
  /** One of a form, with its name above it. Otherwise that is in it, and can have two letters. */
  isField?: boolean;
}

/**
 * A choice that is made now and then, and so takes no more room than its result.
 *
 * On a phone, the list of the system is the best one there is. With a mouse, some systems lay it over the control,
 * as wide as they like, so there it is our own.
 */
export function Select({ name, options, value, onChoose, isField = false }: Props) {
  const isMouse = useMouse();
  const id = useId();
  const nameId = `${id}name`;
  const isSet = !isField && value !== options[0]?.value;
  return (
    <div className={isField ? styles.field : styles.select}>
      {isMouse ? (
        <span id={nameId} className={styles.name}>
          {name}
        </span>
      ) : (
        <label htmlFor={id} className={styles.name}>
          {name}
        </label>
      )}
      <div className={styles.control}>
        {isMouse ? (
          <ListBox
            className={styles.box}
            isSet={isSet}
            {...{ nameId, options, value, onChoose, isField }}
          />
        ) : (
          <select
            id={id}
            className={styles.box}
            value={value}
            data-set={isSet || undefined}
            onChange={({ target }) => onChoose(target.value)}
          >
            {options.map(({ value, name }) => (
              <option key={value} value={value}>
                {name}
              </option>
            ))}
          </select>
        )}
        <ChevronDownIcon />
      </div>
    </div>
  );
}
