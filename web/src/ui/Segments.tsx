import styles from './Segments.module.css';
import ui from './ui.module.css';

interface Props<T> {
  /** What is chosen here, for screen readers. */
  legend: string;
  options: readonly { readonly value: T; readonly name: string }[];
  value: T;
  /** Not called for the one that is chosen already. */
  onChoose: (value: T) => void;
  /** Where it goes. */
  className?: string | undefined;
}

/** A few choices beside each other, one of which is chosen. */
export function Segments<T extends string>(props: Props<T>) {
  const { legend, options, value: current, onChoose, className } = props;
  return (
    <fieldset className={`${styles.segments} ${className ?? ''}`}>
      <legend className={ui.hidden}>{legend}</legend>
      {options.map(({ value, name }) => (
        <button
          key={value}
          type="button"
          aria-pressed={value === current}
          onClick={() => value !== current && onChoose(value)}
        >
          {name}
        </button>
      ))}
    </fieldset>
  );
}
