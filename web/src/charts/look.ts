import { useEffect, useState } from 'react';
import { readRem } from './geometry';
import type { Theme } from './option';

export function themeOf(element: HTMLElement): Theme {
  const style = getComputedStyle(element);
  return {
    color: (name) => style.getPropertyValue(name).trim(),
    font: style.fontFamily,
    fontSize: Number.parseFloat(style.fontSize),
    rem: readRem(),
    px: Number.parseFloat(style.getPropertyValue('--px')) || 1,
    height: element.clientHeight,
  };
}

/** What a canvas has to be painted again for, since it does not follow the style sheets. */
export function useLook(): { isDark: boolean; resolution: number } {
  const [look, setLook] = useState(readLook);
  useEffect(() => {
    const update = () => setLook(readLook());
    const queries = [
      matchMedia('(prefers-color-scheme: dark)'),
      // Changes with the zoom of the browser, and when the window moves to another screen.
      matchMedia(`(resolution: ${look.resolution}dppx)`),
    ];
    for (const query of queries) query.addEventListener('change', update);
    return () => {
      for (const query of queries) query.removeEventListener('change', update);
    };
  }, [look.resolution]);
  return look;
}

function readLook() {
  return {
    isDark: matchMedia('(prefers-color-scheme: dark)').matches,
    resolution: window.devicePixelRatio,
  };
}
