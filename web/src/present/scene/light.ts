import { isFlowing } from '../../format';

/** From which power on something is as bright as it can be, in W. */
const BRIGHTEST_LIGHTS_W = 6000;
/** More, so that a large roof at noon is not the same as a small one. */
const BRIGHTEST_SUN_W = 12_000;

const brightness = (watts: number | null, brightest: number, power: number) =>
  isFlowing(watts) ? Math.min(Math.abs(watts) / brightest, 1) ** power : 0;

/** How bright the windows are, from 0 to 1. By the root, as the eye sees light: a little of it can already be seen. */
export const lampsOf = (watts: number | null) => brightness(watts, BRIGHTEST_LIGHTS_W, 0.5);

/** The same of the sun and what shines because of it. */
export const sunshineOf = (watts: number | null) => brightness(watts, BRIGHTEST_SUN_W, 0.4);
