import { storedChoice, useStored } from '../stored';

const chosen = storedChoice('nichikon.menu');
const COLLAPSED = 'collapsed';

export const collapseMenu = (isCollapsed: boolean) =>
  chosen.choose(isCollapsed ? COLLAPSED : 'open');

/** Whether the menu at the side of a wide screen has only its icons. */
export const useCollapsed = () => useStored(chosen) === COLLAPSED;
