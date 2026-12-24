import { LineChart as EChartsLine } from 'echarts/charts';
import { use } from 'echarts/core';
import { memo } from 'react';
import { Canvas } from './Canvas';
import { type Lines, lineOption } from './option';

use([EChartsLine]);

/**
 * Lines over some time. To be loaded with `lazy()`, because ECharts is larger than all the rest.
 *
 * This is only the picture. `Probe` shows the values, and whoever uses this describes it in words.
 */
export default memo(function LineChart(props: Lines) {
  return <Canvas content={props} optionOf={lineOption} />;
});
