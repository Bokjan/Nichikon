import { ChevronDownIcon } from '../layout/icons';
import styles from './Select.module.css';

interface Props {
  /** Two letters. */
  name: string;
  /** The first one is the usual one. */
  options: readonly { readonly value: string; readonly name: string }[];
  value: string;
  onChoose: (value: string) => void;
}

/** A choice that is made now and then, and so takes no more room than its result. */
export function Select({ name, options, value: current, onChoose }: Props) {
  return (
    <label className={styles.select}>
      <span className={styles.name}>{name}</span>
      <select
        value={current}
        data-set={current !== options[0]?.value || undefined}
        onChange={({ target }) => onChoose(target.value)}
      >
        {options.map(({ value, name }) => (
          <option key={value} value={value}>
            {name}
          </option>
        ))}
      </select>
      <ChevronDownIcon />
    </label>
  );
}
