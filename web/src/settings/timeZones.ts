/** Where the devices are sold. */
const JAPAN = 'Asia/Tokyo';

/** Known since Safari 15.4. */
const others = Intl.supportedValuesOf?.('timeZone') ?? [
  Intl.DateTimeFormat().resolvedOptions().timeZone,
];

/**
 * The time zones to choose from. Japan comes first, and not that of the browser: it cannot be changed
 * later, and somebody may add their home while travelling.
 */
export const TIME_ZONES: readonly { name: string; label: string }[] = [
  { name: JAPAN, label: `日本（${JAPAN}）` },
  ...others.filter((name) => name && name !== JAPAN).map((name) => ({ name, label: name })),
];
