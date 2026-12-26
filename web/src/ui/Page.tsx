import type { MouseEvent, ReactNode } from 'react';
import { Link, useLocation, useNavigate } from 'react-router';
import { ChevronLeftIcon } from '../layout/icons';
import { Heading } from '../pages/Heading';
import styles from './Page.module.css';

interface Props {
  title: string;
  /** What the title is about, for the title of the window: there, nothing else says it. */
  of?: string;
  /** The screen to which this one belongs. */
  back?: { readonly to: string; readonly label: string };
  /** After the title. */
  beside?: ReactNode;
  children: ReactNode;
}

/** A screen of cards below each other, such as the settings and each of their details. */
export function Page({ title, of, back, beside, children }: Props) {
  return (
    <div className={styles.page}>
      <div>
        {back && <BackLink {...back} />}
        <div className={styles.head}>
          <Heading title={of ? `${title}（${of}）` : title} className={styles.title}>
            {title}
          </Heading>
          {beside}
        </div>
      </div>
      {children}
    </div>
  );
}

/**
 * Leads to the screen above. If the user has come from there, it is the same as the button of the browser:
 * otherwise, that one would lead back into the detail afterwards.
 */
function BackLink({ to, label }: { to: string; label: string }) {
  const { state } = useLocation();
  const navigate = useNavigate();
  const goBack = (event: MouseEvent) => {
    const isPlain =
      event.button === 0 && !(event.metaKey || event.ctrlKey || event.shiftKey || event.altKey);
    if (!isPlain || state?.from !== to) return;
    event.preventDefault();
    navigate(-1);
  };
  return (
    <Link to={to} className={styles.back} onClick={goBack}>
      <ChevronLeftIcon />
      {label}
    </Link>
  );
}
