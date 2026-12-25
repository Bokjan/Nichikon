import { GridComponent } from 'echarts/components';
import { type EChartsType, init, use } from 'echarts/core';
import { CanvasRenderer } from 'echarts/renderers';
import { useEffect, useEffectEvent, useRef, useState } from 'react';
import styles from './Canvas.module.css';
import { themeOf, useLook } from './look';
import type { Option, Theme } from './option';

// To a canvas and not as SVG: all charts are painted in the same way, and one of them has thousands of cells,
// each of which would be an element of the page. `HeatCanvas` paints that one without ECharts.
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
  /** What the lengths in the picture follow from. */
  const drawnFor = useRef('');

  const draw = (chart: EChartsType) => {
    if (!host.current || chart.isDisposed()) return;
    const theme = themeOf(host.current);
    drawnFor.current = sizesOf(theme);
    chart.setOption(optionOf(content, theme), { notMerge: true });
  };
  const follow = useEffectEvent((chart: EChartsType) => {
    chart.resize();
    // It would only be wider or higher, with its margins and text as they were.
    if (host.current && sizesOf(themeOf(host.current)) !== drawnFor.current) draw(chart);
  });

  // biome-ignore lint/correctness/useExhaustiveDependencies: a canvas keeps its resolution
  useEffect(() => {
    if (!host.current) return;
    const chart = init(host.current, null, { devicePixelRatio: window.devicePixelRatio });
    const observer = new ResizeObserver(() => follow(chart));
    observer.observe(host.current);
    setChart(chart);
    return () => {
      observer.disconnect();
      chart.dispose();
    };
  }, [look.resolution]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the theme depends on the scheme
  useEffect(() => {
    if (chart) draw(chart);
  }, [chart, content, optionOf, look.isDark]);

  return <div ref={host} className={styles.chart} aria-hidden="true" />;
}

const sizesOf = ({ height, rem }: Theme) => `${height} ${rem}`;
