import { useLayoutEffect, useState } from 'react';
import { useMedia } from '../layout/useMedia';
import { usePaper } from '../layout/usePaper';
import { useWide } from '../layout/useWide';

/** What is at the side: all of the menu, only its icons, or nothing. */
type Menu = 'open' | 'collapsed' | 'none';

/**
 * Whether there is room for all of a dashboard, which is for a content of 84 x 50 em: beside the menu, which has 15 or
 * 5.5 of them, and without it.
 *
 * An em is the text size that the user has chosen, and stays that when a dashboard makes everything larger. So this
 * only follows from the window, and what is shown cannot change what follows from it. A dashboard that grows with a
 * large window still has at least 105 x 67.5 of its own rem.
 */
const ROOM: Readonly<Record<Menu, string>> = {
  open: '(min-width: 99em) and (min-height: 50em)',
  collapsed: '(min-width: 89.5em) and (min-height: 50em)',
  none: '(min-width: 84em) and (min-height: 50em)',
};

/** So low that some things have to be smaller. */
const LOW = '(max-height: 62em)';

/**
 * - `narrow`: a phone, or a tablet that is held upright.
 * - `wide`: the same beside the menu, in two columns.
 * - `dashboard`: everything at once, as high as the window.
 */
export type PresentLayout = 'narrow' | 'wide' | 'dashboard';

/** The same for the whole screen, whose browser may only have a part of it. */
const ALONE_ON_SCREEN = '(min-device-width: 84em) and (min-device-height: 50em)';

/** Whether there would be room without the menu, in the window or if the browser gave all of the screen. */
export function useRoomAlone(): { inWindow: boolean; onScreen: boolean } {
  return { inWindow: useMedia(ROOM.none), onScreen: useMedia(ALONE_ON_SCREEN) };
}

interface Around {
  /** As it is where there is room for one. */
  menu: Menu;
  /** There is something above it that is not always there, and takes some of the height. */
  hasBand: boolean;
}

/** How much 「現在」 shows. */
export function usePresentLayout({ menu, hasBand }: Around): PresentLayout {
  const isWide = useWide();
  const hasRoom = useMedia(ROOM[menu]);
  const isLow = useMedia(LOW) || hasBand;
  const layout = !isWide ? 'narrow' : hasRoom ? 'dashboard' : 'wide';
  const look = layout !== 'dashboard' ? null : isLow ? 'low' : '';
  return useScreen(layout, look);
}

/**
 * Gives the page its look. On paper both are as they were on the screen: another layout would come after the pages have
 * been counted, and with charts that are still empty.
 */
function useScreen(layout: PresentLayout, look: string | null): PresentLayout {
  const isPaper = usePaper();
  const [last, setLast] = useState({ layout, look });
  if (!isPaper && (last.layout !== layout || last.look !== look)) setLast({ layout, look });
  const shown = isPaper ? last : { layout, look };
  // Before anything is painted. See tokens.css.
  useLayoutEffect(() => {
    if (shown.look === null) return;
    const { dataset } = document.documentElement;
    dataset.dashboard = shown.look;
    return () => {
      delete dataset.dashboard;
    };
  }, [shown.look]);
  return shown.layout;
}
