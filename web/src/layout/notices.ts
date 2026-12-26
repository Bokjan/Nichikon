/** Follows the name for screen readers, and beside the icon of the collapsed menu. Elsewhere there is only a dot. */
export const NEW = '（新着あり）';

/** The name of the way to 「お知らせ」, where only its icon can be seen. */
export const noticesName = (hasNew: boolean) => `お知らせ${hasNew ? NEW : ''}`;
