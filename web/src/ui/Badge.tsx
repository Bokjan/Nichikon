import type { ReactNode } from 'react';
import ui from './ui.module.css';

/** One word about what is beside it. */
export const Badge = ({ children }: { children: ReactNode }) => (
  <span className={ui.badge}>{children}</span>
);
