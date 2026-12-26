import { type ReactNode, useEffect, useRef } from 'react';
import { useLocation } from 'react-router';
import { APP_NAME } from '../name';
import { useBefore } from '../ui/visited';

interface Props {
  /** Title of the page in the browser, without the name of the program. */
  title: string;
  className?: string | undefined;
  children?: ReactNode;
}

/**
 * State of a navigation that only changes something on the same screen. What was used for it keeps the
 * focus, and the page is not scrolled.
 */
export const STAY = { stay: true };

/**
 * The main heading of a screen, which also sets the title of the page.
 *
 * It gets the focus after a navigation. The browser does that only when it loads a page: otherwise,
 * the focus would be lost together with the link, and screen readers would say nothing.
 */
export function Heading({ title, className, children = title }: Props) {
  const heading = useRef<HTMLHeadingElement>(null);
  const { key, state } = useLocation();
  const isStaying = state?.stay === true;
  const before = useBefore();
  useEffect(() => {
    document.title = `${title} - ${APP_NAME}`;
  }, [title]);
  useEffect(() => {
    // This is the key of the page that the browser has loaded. One can come back to it.
    const isLoaded = key === 'default' && before === null;
    if (!isLoaded && !isStaying) heading.current?.focus();
  }, [key, before, isStaying]);
  return (
    <h1 ref={heading} tabIndex={-1} className={className}>
      {children}
    </h1>
  );
}
