import { useEffect, useSyncExternalStore } from 'react';
import { useMedia } from '../layout/useMedia';
import { usePaper } from '../layout/usePaper';
import { storedChoice, useStored } from '../stored';
import type { CodeState } from './code';
import { PICTURES, type Picture, pictureOf } from './pictures';

/** The same for all homes. */
const chosen = storedChoice('nichikon.picture');

/** Also the same one again, for one that could not be loaded. */
export function choosePicture({ id, code }: Picture): void {
  code.load();
  code.setBroken(false);
  chosen.choose(id);
}

/** Fetches what may be chosen next, so that it is there at once. */
export function loadPictures(): void {
  for (const { code } of PICTURES) code.load();
}

/** Why another picture than the chosen one is shown. */
export type Instead = 'failed' | 'broken' | 'colors' | 'paper';

export interface ShownPicture {
  /** What was chosen in this browser. */
  readonly chosen: Picture;
  readonly shown: Picture;
  /** `null` until the code is there. */
  readonly Show: CodeState['Show'];
  readonly instead: Instead | null;
}

/** The picture of the flows. If the chosen one cannot be shown, it is the first one, which is always there. */
export function useShownPicture(): ShownPicture {
  const picture = pictureOf(useStored(chosen));
  const { code } = picture;
  const { Show, hasFailed, isBroken } = useSyncExternalStore(code.subscribe, code.read);
  const isPaper = usePaper();
  const isPlain = useMedia('(forced-colors: active)');
  const instead =
    isPaper && picture !== PICTURES[0]
      ? 'paper'
      : isPlain && picture.needsColors
        ? 'colors'
        : hasFailed
          ? 'failed'
          : isBroken
            ? 'broken'
            : null;
  if (instead === null) return { chosen: picture, shown: picture, Show, instead };
  const [first] = PICTURES;
  return { chosen: picture, shown: first, Show: first.code.read().Show, instead };
}

/** The same, and loads it. One that could not be loaded is tried again with each change of `attempt`. */
export function usePicture(attempt: string): ShownPicture {
  const picture = useShownPicture();
  const { code } = picture.chosen;
  // biome-ignore lint/correctness/useExhaustiveDependencies: each of them is another attempt
  useEffect(() => code.load(), [code, attempt]);
  return picture;
}
