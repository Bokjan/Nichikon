/** The hyphen, and what looks like one and is typed instead. */
const HYPHENS = '-\u2010-\u2015\u2212\u30fc';
const TYPED = new RegExp(`^\\s*〒?\\s*(\\d{3})\\s*[${HYPHENS}]?\\s*(\\d{4})\\s*$`);

/** The 7 digits of a postal code in one of the ways in which people write it. `null` if it is none. */
export function readPostalCode(typed: string): string | null {
  // Full-width digits become ordinary ones, and so do spaces and some of the hyphens.
  const [, area, rest] = TYPED.exec(typed.normalize('NFKC')) ?? [];
  return area && rest ? area + rest : null;
}

/** As it is written on a letter. */
export const formatPostalCode = (code: string) => `${code.slice(0, 3)}-${code.slice(3)}`;
