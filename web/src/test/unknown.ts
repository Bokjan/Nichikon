/**
 * What the made-up server has been asked for and knows nothing of. The program takes that for a bad connection and tries
 * again, which a test may not notice, so a test fails if anything is left here at its end (`setup.ts`).
 */
export const unknown: string[] = [];
