import { LineChart as EChartsLine } from 'echarts/charts';
import { GridComponent } from 'echarts/components';
import { type EChartsType, init, use } from 'echarts/core';
import { CanvasRenderer } from 'echarts/renderers';
import { memo, useEffect, useRef, useState } from 'react';
import { readRem } from './geometry';
import styles from './LineChart.module.css';
import { type Lines, lineOption, type Theme } from './option';

// To a canvas and not as SVG: for these lines it makes little difference, but the history will have
// charts with thousands of cells, each of which would be an element of the page.
use([EChartsLine, GridComponent, CanvasRenderer]);

/**
 * Lines over some time. To be loaded with `lazy()`, because ECharts is larger than all the rest.
 *
 * This is only the picture. {@link Probe} shows the values, and whoever uses this describes it in
 * words.
 */
export default memo(function LineChart(props: Lines) {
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
    chart.setOption(lineOption(props, themeOf(host.current)), { notMerge: true });
  }, [chart, props, look.isDark]);

  return <div ref={host} className={styles.chart} aria-hidden="true" />;
});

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
