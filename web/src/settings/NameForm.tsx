import { FieldForm, type FieldFormProps } from './FieldForm';

/** As `MAX_NAME_CHARS` in `crates/server/src/accounts.rs`. */
export const LONGEST_NAME = 50;

/** Asks for the name of something, or for a note about it. */
export function NameForm(props: Omit<FieldFormProps, 'read' | 'wrong' | 'inputMode'>) {
  const read = (typed: string) => {
    const name = typed.trim();
    return (name === '' && !props.isOptional) || [...name].length > LONGEST_NAME ? null : name;
  };
  return <FieldForm {...props} read={read} wrong={['invalid_name', 'name_taken']} />;
}
