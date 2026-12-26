import { storedChoice, useStored } from '../stored';
import { PICTURES, type Picture, pictureOf } from './pictures';

/** The same for all homes. */
const chosen = storedChoice('nichikon.picture');

export const choosePicture = ({ id }: Picture) => chosen.choose(id);

/** The picture of the flows that was chosen in this browser. */
export const usePicture = (): Picture => pictureOf(useStored(chosen));

/** Fetches what may be chosen next, so that it is there at once. If that fails, it is tried again when it is shown. */
export function loadPictures(): void {
  for (const { load } of PICTURES) load?.().catch(() => {});
}
