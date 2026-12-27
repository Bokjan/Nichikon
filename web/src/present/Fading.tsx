import { type ReactNode, useEffect, useState } from 'react';
import styles from './Fading.module.css';

/** As long as in the style sheet. */
const FADE_MS = 4000;

interface Props {
  isShown: boolean;
  /** Where it goes. */
  className?: string | undefined;
  children: ReactNode;
}

/**
 * Comes and goes slowly, as the weather does. It is only there as long as something of it can be seen, so that nothing
 * has to be drawn for what is not.
 */
export function Fading({ isShown, className = '', children }: Props) {
  const [isThere, setThere] = useState(isShown);
  if (isShown && !isThere) setThere(true);
  useEffect(() => {
    if (isShown || !isThere) return;
    const timer = setTimeout(() => setThere(false), FADE_MS);
    return () => clearTimeout(timer);
  }, [isShown, isThere]);
  if (!isThere) return null;
  return (
    <div className={`${styles.fading} ${className}`} data-gone={!isShown || undefined}>
      {children}
    </div>
  );
}
