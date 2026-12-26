import { storedChoice, useStored } from './stored';

/** Light or dark for good, or whatever the system has at the moment. */
export type Appearance = 'system' | 'light' | 'dark';

const chosen = storedChoice('nichikon.appearance');
const DARK = '(prefers-color-scheme: dark)';
/** The system gives the page its own background then, and only colours that fit it can be told from that. */
const FORCED = '(forced-colors: active)';
/** What a phone colours its bars with: `--canvas` of `tokens.css`. */
const BARS = { light: '#eff1f4', dark: '#101214' };

const appearanceOf = (value: string | null): Appearance =>
  value === 'light' || value === 'dark' ? value : 'system';

export const chooseAppearance = (value: Appearance) => chosen.choose(value);
export const useAppearance = (): Appearance => appearanceOf(useStored(chosen));

const listeners = new Set<() => void>();

/** What the style sheets go by, too. They have no way to ask what was chosen. */
export const isDark = () => document.documentElement.dataset.scheme === 'dark';

/** For what is not drawn by a style sheet. Called after everything else has changed. */
export function watchScheme(onChange: () => void): () => void {
  listeners.add(onChange);
  return () => void listeners.delete(onChange);
}

function apply() {
  const appearance = matchMedia(FORCED).matches ? 'system' : appearanceOf(chosen.read());
  const scheme =
    appearance === 'system' ? (matchMedia(DARK).matches ? 'dark' : 'light') : appearance;
  const { dataset } = document.documentElement;
  if (dataset.scheme === scheme) return;
  dataset.scheme = scheme;
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', BARS[scheme]);
  for (const tell of listeners) tell();
}

/** From now on, the page has the colours that were chosen here or in another tab, or those of the system. */
export function followAppearance(): () => void {
  apply();
  const system = [DARK, FORCED].map((query) => matchMedia(query));
  for (const query of system) query.addEventListener('change', apply);
  const stop = chosen.subscribe(apply);
  return () => {
    for (const query of system) query.removeEventListener('change', apply);
    stop();
  };
}
