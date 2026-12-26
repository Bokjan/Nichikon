// Runs before anything is painted, see `build/early.ts`. The rest of the program comes later, and a page that is light
// for a moment dazzles in the dark. `appearance.ts` does the same from then on; a test compares the two.
(() => {
  let chosen = null;
  try {
    chosen = localStorage.getItem('nichikon.appearance');
  } catch {
    // Nothing can be stored, so nothing has been chosen.
  }
  // With forced colours, the background is that of the system.
  if (matchMedia('(forced-colors: active)').matches) chosen = null;
  const isDark =
    chosen === 'dark' || (chosen !== 'light' && matchMedia('(prefers-color-scheme: dark)').matches);
  document.documentElement.dataset.scheme = isDark ? 'dark' : 'light';
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute('content', isDark ? '#101214' : '#eff1f4');
})();
