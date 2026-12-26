import type { ReactNode } from 'react';
import styles from './icons.module.css';

/** Icons are decoration: what they stand for is always said in words as well. */
function Icon({ children }: { children: ReactNode }) {
  return (
    <svg
      aria-hidden="true"
      className={styles.icon}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {children}
    </svg>
  );
}

export const ChevronDownIcon = () => (
  <Icon>
    <path d="m6 9 6 6 6-6" />
  </Icon>
);

export const ChevronLeftIcon = () => (
  <Icon>
    <path d="m15 6-6 6 6 6" />
  </Icon>
);

export const ChevronRightIcon = () => (
  <Icon>
    <path d="m9 6 6 6-6 6" />
  </Icon>
);

export const CalendarIcon = () => (
  <Icon>
    <path d="M5 5h14a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM4 10h16M8 3v4m8-4v4" />
  </Icon>
);

/** A curve over time. */
export const HistoryIcon = () => (
  <Icon>
    <path d="M4 4v16h16M7 15l4-6 4 4 5-7" />
  </Icon>
);

/** A sheet with some lines. */
export const ReportIcon = () => (
  <Icon>
    <path d="M7 3h7l5 5v12a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM14 3v5h5M9.5 13h6m-6 4h6" />
  </Icon>
);

/** A picture in its frame. */
export const PictureIcon = () => (
  <Icon>
    <path d="M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM4.5 16.5 9 12l3.5 3.5 2.5-2.5 4.5 4.5" />
    <circle cx="15" cy="8.5" r="1" />
  </Icon>
);

export const PrintIcon = () => (
  <Icon>
    <path d="M7 9V4h10v5M7 17H4V9h16v8h-3M7 14h10v6H7z" />
  </Icon>
);

export const CheckIcon = () => (
  <Icon>
    <path d="m5 12 5 5 9-10" />
  </Icon>
);

export const HouseIcon = () => (
  <Icon>
    <path d="M4 11 12 4l8 7v8a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1zM10 20v-6h4v6" />
  </Icon>
);

/** A bolt, for the present flow of power. */
export const NowIcon = () => (
  <Icon>
    <path d="M13 3 5 14h6l-1 7 8-11h-6z" />
  </Icon>
);

/**
 * A bell, and with a dot if there is something new. The bell leaves room for it, so that both can be told apart on
 * every background. Everything else stays where it is.
 */
export const NoticesIcon = ({ hasNew }: { hasNew: boolean }) => (
  <Icon>
    {hasNew ? (
      <>
        <path d="M12 3.5a6 6 0 0 0-6 6v6l-1.5 2h15l-1.5-2v-4M10 20.5h4" />
        <circle cx="18" cy="5.5" r="4" className={styles.dot} />
      </>
    ) : (
      <path d="M12 3.5a6 6 0 0 1 6 6v6l1.5 2h-15l1.5-2v-6a6 6 0 0 1 6-6zM10 20.5h4" />
    )}
  </Icon>
);

/** Sliders. */
export const SettingsIcon = () => (
  <Icon>
    <path d="M4 7h9m5 0h2M4 17h2m5 0h9" />
    <circle cx="15.5" cy="7" r="2.5" />
    <circle cx="8.5" cy="17" r="2.5" />
  </Icon>
);

export const UsersIcon = () => (
  <Icon>
    <circle cx="9" cy="8" r="3.5" />
    <path d="M2.5 20c0-3.6 2.9-6 6.5-6s6.5 2.4 6.5 6M16 4.8a3.5 3.5 0 0 1 0 6.4M18 14.5c2.1.8 3.5 2.8 3.5 5.5" />
  </Icon>
);

export const ReloadIcon = () => (
  <Icon>
    <path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3L20 9.4M20 4v5.4h-5.4" />
  </Icon>
);

export const SunIcon = () => (
  <Icon>
    <circle cx="12" cy="12" r="4" />
    <path d="M12 3v2m0 14v2M3 12h2m14 0h2M5.6 5.6 7 7m10 10 1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4" />
  </Icon>
);

/** A pylon, for the public grid. */
export const GridIcon = () => (
  <Icon>
    <path d="M8 21 11 3h2l3 18M5 8h14M6 13h12M9.5 13l5.8 4.5M14.5 13l-5.8 4.5" />
  </Icon>
);

export const BatteryIcon = () => (
  <Icon>
    <path d="M10 3h4M8 6h8a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1zM10 17h4m-4-4h4" />
  </Icon>
);

/** The corners of a screen. */
export const FullIcon = () => (
  <Icon>
    <path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5" />
  </Icon>
);

/** A menu at the side. */
export const MenuIcon = () => (
  <Icon>
    <path d="M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM9.5 4v16" />
  </Icon>
);

/** The same, with where its edge goes. */
export const CollapseIcon = () => (
  <Icon>
    <path d="M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM9.5 4v16M16 9.5 13.5 12l2.5 2.5" />
  </Icon>
);

export const ExpandIcon = () => (
  <Icon>
    <path d="M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM9.5 4v16M13.5 9.5 16 12l-2.5 2.5" />
  </Icon>
);

/** One of several. */
export const ChooseIcon = () => (
  <Icon>
    <path d="m8 9 4-4 4 4M8 15l4 4 4-4" />
  </Icon>
);

export const WarningIcon = () => (
  <Icon>
    <path d="M12 4 2.5 20h19zM12 10v4m0 3v.01" />
  </Icon>
);

export const InfoIcon = () => (
  <Icon>
    <circle cx="12" cy="12" r="9" />
    <path d="M12 11v5m0-8v.01" />
  </Icon>
);

/**
 * The four things between which power flows, each with its icon everywhere. What flows the other way, to the grid
 * and from the battery, only has another colour.
 */
export const PLACE_ICONS = {
  solar: SunIcon,
  grid: GridIcon,
  sold: GridIcon,
  house: HouseIcon,
  battery: BatteryIcon,
  discharged: BatteryIcon,
} as const;
