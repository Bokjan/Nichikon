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
  /** What the lengths in the picture follow from. Empty if it is not the present picture. */
  const drawnFor = useRef('');

  const draw = (chart: EChartsType) => {
    if (!host.current || chart.isDisposed()) return;
    drawnFor.current = '';
    if (isHidden(host.current)) return;
    const theme = themeOf(host.current);
    drawnFor.current = sizesOf(theme);
    chart.setOption(optionOf(content, theme), { notMerge: true });
  };
  const follow = useEffectEvent((chart: EChartsType) => {
    if (!host.current || isHidden(host.current)) return;
    chart.resize();
    // It would only be wider or higher, with its margins and text as they were.
    if (sizesOf(themeOf(host.current)) !== drawnFor.current) draw(chart);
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
    if (!chart) return;
    // It has another width, and is printed before the observer would tell.
    if (look.isPaper && host.current && !isHidden(host.current)) chart.resize();
    draw(chart);
    if (look.isPaper) settle(host.current);
  }, [chart, content, optionOf, look.isDark, look.isPaper]);

  return <div ref={host} className={styles.chart} aria-hidden="true" />;
}

/**
 * Of what is painted just before it is printed, Chrome puts the single steps into a PDF. One of them makes the canvas
 * empty, and Preview on a Mac does so with a corner of the page. A canvas that is read again and again is kept as the
 * picture that it is, and that is what is printed then.
 */
function settle(host: HTMLElement | null) {
  for (const canvas of host?.querySelectorAll('canvas') ?? []) {
    for (let i = 0; i < READINGS; i++) canvas.getContext('2d')?.getImageData(0, 0, 1, 1);
  }
}

/** Two are not enough. */
const READINGS = 3;

/**
 * As on a phone while it shows the table instead. ECharts would take the `100%` of the style sheet for 100 pixels, and
 * fail at a colour that changes at a part of no height. After that, it ignores everything, so the chart waits.
 */
const isHidden = (host: HTMLElement) => host.clientHeight === 0;

const sizesOf = ({ height, rem }: Theme) => `${height} ${rem}`;
