import type { Shaded } from '../../charts/shades';

/** The parts of 「詳しく」, in their order. */
export type DetailName = 'hours' | 'average' | 'flows' | 'battery' | 'peaks';

/** What stays the same on the way to other periods. */
export interface DetailsState {
  /** What is unfolded on a phone. On a wide screen, everything is. */
  readonly open: readonly DetailName[];
  /** Which amount the hours show. */
  readonly shown: Shaded;
}

export const NO_DETAILS: DetailsState = { open: [], shown: 'house' };
