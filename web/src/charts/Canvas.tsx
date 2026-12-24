import { GridComponent } from 'echarts/components';
import { type EChartsType, init, use } from 'echarts/core';
import { CanvasRenderer } from 'echarts/renderers';
import { useEffect, useRef, useState } from 'react';
import styles from './Canvas.module.css';
import { readRem } from './geometry';
import type { Option, Theme } from './option';

// To a canvas and not as SVG: for these charts it makes little difference, but the history will have
// some with thousands of cells, each of which would be an element of the page.
use([GridComponent, CanvasRenderer]);

interface Props<T> {
  /** What to draw. The same object as long as nothing changes in it. */
  content: T;
  /** Describes it for ECharts. */
  optionOf: (content: T, theme: Theme) => Option;
}

/** Something that ECharts draws, as large as what it is in. Whoever uses it describes it in words. */
export function Canvas<T>({ content, optionOf }: Props<T>) {
  const host = useRef<HTMLDivElement>(null);
  const [chart, setChart] = useState<EChartsType | null>(null);
  const look = useLook();

  // biome-ignore lint/correctness/useExhaustiveDependencies: a canvas keeps its resolution
  useEffect(() => {
    if (!host.current) return;
    const chart = init(host.current, null, { devicePixelRatio: window.devicePixelRatio });
    const observer = new ResizeObserver(() => chart.resize());
    observer.observe(host.current);
    setChart(chart);
    return () => {
      observer.disconnect();
      chart.dispose();
    };
  }, [look.resolution]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the theme depends on the scheme
  useEffect(() => {
    if (!host.current || !chart || chart.isDisposed()) return;
    chart.setOption(optionOf(content, themeOf(host.current)), { notMerge: true });
  }, [chart, content, optionOf, look.isDark]);

  return <div ref={host} className={styles.chart} aria-hidden="true" />;
}

function themeOf(element: HTMLElement): Theme {
  const style = getComputedStyle(element);
  return {
    color: (name) => style.getPropertyValue(name).trim(),
    font: style.fontFamily,
    fontSize: Number.parseFloat(style.fontSize),
    rem: readRem(),
  };
}

/** What a canvas has to be painted again for, since it does not follow the style sheets. */
function useLook(): { isDark: boolean; resolution: number } {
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
